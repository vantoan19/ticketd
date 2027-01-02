//! What the Chat screens read: stored Chat records and the host's live state, worded and
//! shaped for display. Nothing here is a harness wire format, and nothing here decides
//! what runs; it only describes what the core and the host already know.
use std::collections::{HashMap, HashSet};

use serde::Serialize;

use ticketd_chat_host::attention::{self, Asking, Facts, HandingOver, Rank, Status};
use ticketd_chat_host::conditions::ChatProblemKind;
use ticketd_chat_host::{
    AGENT_CHANGES_RECORD_NAME, Activity, ApprovalDecision, CONTEXT_RECORD_NAME, ChatLive,
    ChatProblem, FileTargets, InteractionKind, OmittedFiles, ProblemKind, QuestionOption,
    ReadAction, RunAction, SearchScope, StepAction, StepOutcomeOverride, StopState, ToolEvidence,
    ToolStep, TurnEnding, WebAction, read_tool_steps,
};
pub use ticketd_core::SubAgentLinkedTicket;
use ticketd_core::harnesses::{ResumePolicy, descriptor};
use ticketd_core::{
    BackgroundTaskState, BackgroundTaskStopper, Chat, ChatAgentChange, ChatAttachment,
    ChatBackgroundTask, ChatDelivery, ChatInputStanding, ChatInteraction, ChatInteractionKind,
    ChatInteractionState, ChatItem, ChatMessage, ChatMessageNote, ChatOwner, ChatRole,
    ChatSessionOrigin, ChatSubAgent, ChatSubAgentRun, ChatSubAgentState, ChatSubAgentStopper,
    ChatSubmissionIntent, ChatSuggestion, ChatTool, ChatToolState, ChatTurn, ChatTurnStarter,
    ChatTurnState, HandoverOutcome, HandoverPhase, ProjectStatusRef, SuggestedTicket,
    TurnHarnesses,
};

use crate::background_task_output;
use crate::chat_reports::{self, ContextView, FileView, PlanStepView, Report, SettingsView};
use crate::chat_ticketd::{self, Call};
use crate::chats::HeldMessage;
use crate::chats::WaitingReplyView;
use crate::folder_probe::Branch;
use crate::handover_view::{self, HandoverName, HandoverParty, HandoverState, HandoverUnconfirmed};
use ticketd_chat_host::{ApprovalOptionKind, step_kind};

mod tool_words;

pub fn harness_name(id: &str) -> &str {
    ticketd_core::harnesses::descriptor(id).map_or(id, |descriptor| descriptor.name)
}

/// Where the harness's publisher explains installing and updating it.
pub fn help_url(harness: &str) -> Option<&'static str> {
    ticketd_core::harnesses::descriptor(harness).map(|descriptor| descriptor.help_url)
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub kind: ChatProblemKind,
    /// What the notice is titled; the list row says the same of a failed turn.
    pub title: String,
    /// Observed now, it keeps the Chat from taking a new message.
    pub blocks_send: bool,
    pub message: Option<String>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history_recovery: Option<HistoryRecovery>,
    pub command: Option<String>,
    pub help_url: Option<String>,
    pub path: Option<String>,
    pub message_id: Option<String>,
    /// When the provider said a usage limit resets, in seconds since the Unix epoch.
    /// `None` when it did not say.
    pub resets_at: Option<i64>,
    /// The problem is why the last turn stopped, not a condition observed now: it is
    /// told, and it does not stop the next message.
    pub past: bool,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoryRecovery {
    StartFresh,
    SelectHistory,
}

fn history_recovery(harness: &str) -> Option<HistoryRecovery> {
    let policy = descriptor(harness)?.resume;
    Some(match policy {
        ResumePolicy::NativeOnly => HistoryRecovery::StartFresh,
        ResumePolicy::NativeOrReplay => HistoryRecovery::SelectHistory,
    })
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LinkedRecord {
    Plan {
        id: String,
        title: String,
    },
    Ticket {
        id: String,
        reference: String,
        title: String,
        status: String,
        #[cfg_attr(test, ts(optional))]
        #[serde(skip_serializing_if = "Option::is_none")]
        project_status: Option<ProjectStatusRef>,
    },
    Document {
        id: String,
        title: String,
    },
    Project {
        id: String,
        title: String,
        archived: bool,
    },
}

#[cfg_attr(test, derive(ts_rs::TS))]
/// What a step acted on: a path relative to the Chat's folder (`~` for the home
/// folder outside it), a pattern, a query or a page.
/// One of New Chat's suggestions, with the tickets it links as the composer shows them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Suggestion {
    Continue {
        ticket: LinkedRecord,
        at: Option<String>,
    },
    Review {
        ticket: LinkedRecord,
        at: Option<String>,
    },
    /// `count` unread entries about the linked tickets; `at` is the newest.
    Triage {
        count: usize,
        links: Vec<LinkedRecord>,
        at: String,
    },
}

impl From<ChatSuggestion> for Suggestion {
    fn from(suggestion: ChatSuggestion) -> Self {
        let record = |ticket: SuggestedTicket| LinkedRecord::Ticket {
            id: ticket.id,
            reference: ticket.reference,
            title: ticket.title,
            status: ticket.status.to_string(),
            project_status: ticket.project_status,
        };
        match suggestion {
            ChatSuggestion::Continue { ticket, at } => Self::Continue {
                ticket: record(ticket),
                at,
            },
            ChatSuggestion::Review { ticket, at } => Self::Review {
                ticket: record(ticket),
                at,
            },
            ChatSuggestion::Triage { count, links, at } => Self::Triage {
                count,
                links: links.into_iter().map(record).collect(),
                at,
            },
        }
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StepTarget {
    pub text: String,
    /// The lines read, first and last.
    pub lines: Option<[u32; 2]>,
    /// Where a search looked.
    pub scope: Option<String>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "ChatStep"))]
/// One tool call as a step row. Classified from the stored tool each time the view is
/// built, so older records read the same way and nothing new is stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Step {
    /// `read`, `search`, `edit`, `create`, `delete`, `run`, `web` or `other`.
    pub kind: &'static str,
    /// `list` (a read that lists folders), `fetch` (a web page) or `script` (a
    /// command that runs a script given on its input).
    pub variant: Option<&'static str>,
    /// Readable text for a step without targets: the command, the tool, or what
    /// ticketd did.
    pub target: String,
    pub targets: Vec<StepTarget>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub omitted_files: Option<OmittedFilesView>,
    #[cfg_attr(
        test,
        ts(
            type = "Array<{ id: string; kind: 'screenshot' | 'opened_image' | 'generated_image' | 'tool_image'; width: number | null; height: number | null; source: 'inline' | 'verified_file' | 'unverified_file'; capture?: { viewport?: { width: number; height: number }; captured_at_ms?: number; theme?: 'light' | 'dark' } }>",
            optional
        )
    )]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pictures: Option<Vec<ticketd_chat_host::StepPicture>>,
    /// The command without its shell wrappers, for a command step.
    pub command: Option<String>,
    #[cfg_attr(test, ts(optional))]
    /// The harness's own one-line account of a command, when it gave one. Absent from
    /// the record, so a view that predates it reads the same row.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub exit_code: Option<i64>,
    /// Where the command ran, when that is not the Chat's folder.
    pub folder: Option<String>,
    pub timed_out: bool,
    pub duration_ms: Option<i64>,
    /// A search that finished and found nothing.
    pub no_matches: bool,
    /// `running`, `done`, `failed`, `declined`, `not_finished` (the turn ended first)
    /// or `unknown` (contact was lost): a step not `done` is not told as done.
    pub state: &'static str,
    pub result: Option<String>,
    /// The output's last lines: what a view shows until the row opens.
    pub output: Option<String>,
    /// Set when `output` holds only the last lines: where to read all of it.
    pub full_output: Option<FullOutput>,
    /// When the host recorded the call, for a running step's clock. Absent from calls
    /// recorded before ticketd kept it.
    pub started_at: Option<String>,
    /// Lines the step added and removed, when the harness said: the diffstat.
    pub added_lines: Option<u32>,
    pub removed_lines: Option<u32>,
    /// What the person decided when the harness asked to take this step ("You declined
    /// this"): the approval folds into the step it was asked for.
    pub decision: Option<String>,
    /// A command that only calls ticketd, as sentences ("Set T-MP4 to In progress").
    /// `command` keeps exactly what runs.
    pub ticketd: Option<Vec<Call>>,
    /// The harness waits for the person to approve this step: the request card says it,
    /// so the step has no row of its own until it is decided.
    pub awaiting: bool,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OmittedFilesView {
    /// Older compact patches can reveal missing paths without their count.
    pub count: Option<u32>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
/// Where a step's whole output is read when its row opens (`chat_step_output`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FullOutput {
    pub tool_id: String,
    pub bytes: usize,
}

/// The lines of output a step carries until its row opens; tool output is kept up to
/// 1 MiB, and every snapshot and update would carry it.
const OUTPUT_TAIL_LINES: usize = 20;
/// The most a step carries even when its last lines are long.
const OUTPUT_TAIL_BYTES: usize = 4096;

/// The last `OUTPUT_TAIL_LINES` lines of `output`, at most `OUTPUT_TAIL_BYTES` long.
fn output_tail(output: &str) -> &str {
    let body = output.strip_suffix('\n').unwrap_or(output);
    let lines = body
        .rmatch_indices('\n')
        .nth(OUTPUT_TAIL_LINES - 1)
        .map_or(0, |(at, _)| at + 1);
    let mut start = lines.max(output.len().saturating_sub(OUTPUT_TAIL_BYTES));
    while !output.is_char_boundary(start) {
        start += 1;
    }
    &output[start..]
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RequestOption {
    pub id: String,
    pub label: String,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval_scope: Option<ApprovalScope>,
}

/// Presentation scope for a known choice, independent of the option ID.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalScope {
    AllowOnce,
    AllowForSession,
    AllowAlways,
    DenyOnce,
    DenyAlways,
}

impl From<ApprovalOptionKind> for ApprovalScope {
    fn from(kind: ApprovalOptionKind) -> Self {
        match kind {
            ApprovalOptionKind::AllowOnce => Self::AllowOnce,
            ApprovalOptionKind::AllowAlways => Self::AllowAlways,
            ApprovalOptionKind::RejectOnce => Self::DenyOnce,
            ApprovalOptionKind::RejectAlways => Self::DenyAlways,
        }
    }
}

/// One part of a question that has several, or that allows several answers.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RequestPart {
    pub id: String,
    pub prompt: String,
    /// Empty when the answer is written.
    pub options: Vec<RequestOption>,
    pub multi_select: bool,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConnectorApprovalView {
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connector: Option<String>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
    /// The signed-in account the call uses.
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// The exact item or destination; `place_title` names it when it is known.
    pub place: String,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place_title: Option<String>,
    pub before: Option<String>,
    pub exact: String,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<ConnectorApprovalPreviewView>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub irreversible: Option<bool>,
}

impl From<ticketd_core::connector_calls::ConnectorApproval> for ConnectorApprovalView {
    fn from(approval: ticketd_core::connector_calls::ConnectorApproval) -> Self {
        Self {
            connector: approval
                .tool_review
                .as_ref()
                .map(|key| key.connector.clone()),
            service: Some(approval.service),
            account: approval.account,
            place: approval.place,
            place_title: approval.place_title,
            before: approval.before,
            exact: approval.exact,
            preview: approval.preview.map(Into::into),
            irreversible: approval
                .tool_review
                .is_some_and(|key| key.kind == ticketd_core::connector_setup::ToolKind::Delete)
                .then_some(true),
        }
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConnectorApprovalPreviewView {
    Page {
        title: String,
        markdown: String,
    },
    Comment {
        markdown: String,
    },
    Change {
        replacement: String,
    },
    Comparison {
        passages: Vec<ConnectorChangePassageView>,
    },
    Delete,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConnectorChangePassageView {
    /// The field, or the heading above a passage of a page.
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub before: String,
    pub after: String,
}

impl From<ticketd_core::connector_calls::ConnectorApprovalPreview>
    for ConnectorApprovalPreviewView
{
    fn from(preview: ticketd_core::connector_calls::ConnectorApprovalPreview) -> Self {
        use ticketd_core::connector_calls::ConnectorApprovalPreview;
        match preview {
            ConnectorApprovalPreview::Page { title, markdown } => Self::Page { title, markdown },
            ConnectorApprovalPreview::Comment { markdown } => Self::Comment { markdown },
            ConnectorApprovalPreview::Change { replacement } => Self::Change { replacement },
            ConnectorApprovalPreview::Comparison { passages } => Self::Comparison {
                passages: passages
                    .into_iter()
                    .map(|passage| ConnectorChangePassageView {
                        label: passage.label,
                        before: passage.before,
                        after: passage.after,
                    })
                    .collect(),
            },
            ConnectorApprovalPreview::Delete => Self::Delete,
        }
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Item {
    User {
        id: String,
        at: String,
        text: String,
        #[cfg_attr(test, ts(as = "Option<_>", optional))]
        #[serde(skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<ChatAttachment>,
        delivery: &'static str,
        /// The turn or sub-agent run that took this message.
        turn_id: Option<String>,
        #[cfg_attr(test, ts(optional))]
        #[serde(skip_serializing_if = "Option::is_none")]
        owner: Option<String>,
        /// Sent to steer a turn in progress: what follows is a new segment of it.
        steer: bool,
        #[cfg_attr(test, ts(optional))]
        /// What ticketd added for the harness, when it did.
        #[serde(skip_serializing_if = "Option::is_none")]
        note: Option<ChatMessageNote>,
        /// Set when a handoff sent this and nobody knows whether it arrived.
        #[cfg_attr(test, ts(optional))]
        #[serde(skip_serializing_if = "Option::is_none")]
        handoff: Option<Box<HandoverUnconfirmed>>,
    },
    Response {
        id: String,
        at: String,
        text: String,
        state: &'static str,
        turn_id: Option<String>,
        #[cfg_attr(test, ts(optional))]
        /// The sub-agent whose words these are; absent for the main agent's.
        #[serde(skip_serializing_if = "Option::is_none")]
        owner: Option<String>,
    },
    Steps {
        id: String,
        at: String,
        steps: Vec<Step>,
        turn_id: Option<String>,
        #[cfg_attr(test, ts(optional))]
        /// The sub-agent whose Steps these are; absent for the main agent's.
        #[serde(skip_serializing_if = "Option::is_none")]
        owner: Option<String>,
    },
    /// What the agent changed in ticketd during a turn.
    Records {
        id: String,
        at: String,
        changes: Vec<ChatAgentChange>,
        /// For each change, whether its record is now `trashed` or `deleted`; such a
        /// record is named, not linked. Filled in where the workspace can be read.
        gone: Vec<Option<&'static str>>,
        /// The turn's changes up to this call, netted by the Chat host's one rule
        /// (`attention::net_changes`): what the records row says. `changes` stay as
        /// they are, for the fold's step rows. The turn's last records item holds the
        /// whole turn's.
        net: Vec<ChatAgentChange>,
        /// For each net change, as `gone` is for `changes`.
        net_gone: Vec<Option<&'static str>>,
        turn_id: Option<String>,
        #[cfg_attr(test, ts(optional))]
        /// The sub-agent whose run's changes these are; absent for the main agent's.
        #[serde(skip_serializing_if = "Option::is_none")]
        owner: Option<String>,
    },
    /// When a turn started and ended, and how. It has no row of its own: the view folds
    /// the turn's items under one line that says this.
    Turn {
        /// `turn:` and the turn's id, apart from the id of its end marker.
        id: String,
        at: String,
        turn_id: String,
        started_at: String,
        ended_at: Option<String>,
        #[cfg_attr(test, ts(optional))]
        /// The Harness that ran it, whatever the Chat is on now.
        #[serde(skip_serializing_if = "Option::is_none")]
        harness: Option<HandoverName>,
        #[cfg_attr(test, ts(optional))]
        /// The name of the model that answered it; absent while it runs and when it was
        /// never told.
        #[serde(skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        /// `active`, `completed`, `stopped` (by the person), `quit` (ticketd stopped it),
        /// `failed` or `lost` (contact was lost, so how it ended is unknown).
        outcome: &'static str,
        #[cfg_attr(test, ts(optional))]
        /// The sub-agent whose run this is (its `turn_id` is then the run's); absent for
        /// the main agent's turns.
        #[serde(skip_serializing_if = "Option::is_none")]
        owner: Option<String>,
        #[cfg_attr(test, ts(optional))]
        /// Who started the turn when the person did not; absent when their message did.
        #[serde(skip_serializing_if = "Option::is_none")]
        origin: Option<TurnOriginView>,
    },
    Request {
        id: String,
        at: String,
        /// For a sub-agent's request, the run it asked in (the sub-agent's own "turn").
        turn_id: Option<String>,
        #[cfg_attr(test, ts(optional))]
        /// The sub-agent that asked; absent for the main agent. Its title is written before
        /// `title` by the interface, which is why `title` then has no harness name.
        #[serde(skip_serializing_if = "Option::is_none")]
        owner: Option<String>,
        request: &'static str,
        title: String,
        subject: Option<String>,
        /// Why the harness asks, apart from what would run.
        reason: Option<String>,
        options: Vec<RequestOption>,
        free_text: bool,
        #[cfg_attr(test, ts(optional))]
        /// A pending question's parts, when one choice or one text cannot answer it.
        #[serde(skip_serializing_if = "Option::is_none")]
        parts: Option<Vec<RequestPart>>,
        state: &'static str,
        outcome: Option<String>,
        /// For an answered question, the answer as given.
        answer: Option<String>,
        /// An answered approval: its decision is told on the step it was asked for, so
        /// it has no row of its own. Receipts are kept for questions and expiries.
        folded: bool,
        /// When it was answered or expired; `at` is when it was asked. Absent from
        /// requests recorded before ticketd kept them.
        resolved_at: Option<String>,
        /// Exactly what would run, when `subject` shows it shortened or as sentences.
        command: Option<String>,
        #[cfg_attr(test, ts(optional))]
        /// The command’s execution folder when it differs from the Chat’s.
        #[serde(skip_serializing_if = "Option::is_none")]
        folder: Option<String>,
        /// A command that only calls ticketd, as sentences after the title.
        ticketd: Option<Vec<Call>>,
        #[cfg_attr(test, ts(optional))]
        #[serde(skip_serializing_if = "Option::is_none")]
        connector_approval: Option<Box<ConnectorApprovalView>>,
        #[cfg_attr(test, ts(optional))]
        #[serde(skip_serializing_if = "Option::is_none")]
        proposed_edits: Option<Vec<ticketd_core::ChatFileDiff>>,
    },
    Marker {
        id: String,
        at: String,
        reason: &'static str,
        message: Option<String>,
        /// Set for the marker that ends a turn.
        turn_id: Option<String>,
        #[cfg_attr(test, ts(optional))]
        /// The sub-agent it is about; absent for the main agent's.
        #[serde(skip_serializing_if = "Option::is_none")]
        owner: Option<String>,
        #[cfg_attr(test, ts(optional))]
        /// For `sub_agents_stopped`: how many.
        #[serde(skip_serializing_if = "Option::is_none")]
        count: Option<i64>,
        #[cfg_attr(test, ts(optional))]
        /// A turn that failed at the provider's usage limit: a stop, not a failure.
        #[serde(skip_serializing_if = "Option::is_none")]
        usage_limit: Option<bool>,
    },
    Session {
        id: String,
        at: String,
        history: &'static str,
        count: usize,
    },
    /// Where the work of the Chat changed hands, right before the message that did it.
    Handover {
        id: String,
        at: String,
        handover_id: String,
        from: Box<HandoverParty>,
        to: Box<HandoverParty>,
        /// How many parts went with the message.
        parts: usize,
    },
    /// One run of a sub-agent, as the row in its parent's transcript says it. The row is
    /// the parent sub-agent's (absent for a direct sub-agent of the main agent), and in
    /// the parent's turn or run that it began in.
    SubAgent {
        id: String,
        at: String,
        turn_id: Option<String>,
        #[cfg_attr(test, ts(optional))]
        #[serde(skip_serializing_if = "Option::is_none")]
        owner: Option<String>,
        /// The sub-agent this is a run of; its record is in `ChatState.sub_agents`.
        sub_agent: String,
        run: i64,
        status: &'static str,
        stopped_by: Option<&'static str>,
        stop_reason: Option<String>,
        #[cfg_attr(test, ts(optional))]
        /// Why this run failed, when `status` is `failed` and the harness reported a reason.
        #[serde(skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
        started_at: String,
        ended_at: Option<String>,
    },
    /// One reasoning item of a turn. Times are milliseconds since the Unix epoch.
    Reasoning {
        id: String,
        at: String,
        turn_id: String,
        state: &'static str,
        started_at: Option<i64>,
        ended_at: Option<i64>,
        text: Option<String>,
        heading: Option<String>,
        #[cfg_attr(test, ts(optional))]
        /// The sub-agent whose reasoning it is; absent for the main agent's.
        #[serde(skip_serializing_if = "Option::is_none")]
        owner: Option<String>,
    },
    /// A turn's plan, as the harness last reported it.
    Plan {
        id: String,
        at: String,
        turn_id: String,
        state: &'static str,
        steps: Vec<PlanStepView>,
        explanation: Option<String>,
    },
    /// The files a turn changed.
    Files {
        id: String,
        at: String,
        turn_id: String,
        state: &'static str,
        files: Vec<FileView>,
        #[cfg_attr(test, ts(optional))]
        /// The sub-agent whose run's files these are; absent for the main agent's.
        #[serde(skip_serializing_if = "Option::is_none")]
        owner: Option<String>,
    },
}

impl Item {
    pub(crate) fn id(&self) -> &str {
        match self {
            Self::User { id, .. }
            | Self::Response { id, .. }
            | Self::Steps { id, .. }
            | Self::Records { id, .. }
            | Self::Turn { id, .. }
            | Self::Request { id, .. }
            | Self::Marker { id, .. }
            | Self::Session { id, .. }
            | Self::Handover { id, .. }
            | Self::SubAgent { id, .. }
            | Self::Reasoning { id, .. }
            | Self::Plan { id, .. }
            | Self::Files { id, .. } => id,
        }
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
/// Who started a turn the person did not: the Chat's harness resuming the main agent by
/// itself (`harness`), ticketd waking it after a sub-agent finished (`ticketd`), or
/// ticketd continuing it after a usage limit reset (`ticketd_continue`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TurnOriginView {
    pub by: &'static str,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sub_agent: Option<String>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HarnessRef {
    pub id: String,
    pub name: String,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mark_id: Option<&'static str>,
    pub permissions: Option<String>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
/// Another Chat that uses the same folder, as the context popover lists it to open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SharedChat {
    pub id: String,
    pub title: String,
    /// "active" or "archived": the list it opens under.
    pub retention: &'static str,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Folder {
    pub path: String,
    pub name: String,
    pub managed: bool,
    pub missing: bool,
    pub shared_with: Vec<SharedChat>,
    /// The git branch checked out in the folder, read now; `None` outside a repository.
    pub branch: Option<BranchView>,
    /// The Project whose folder holds the Chat's, else the first linked Project.
    pub project: Option<ProjectRef>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
/// `branch` (with its name), `detached` (with the short commit) or `unreadable`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BranchView {
    pub kind: &'static str,
    pub name: Option<String>,
}

impl From<&Branch> for BranchView {
    fn from(branch: &Branch) -> Self {
        match branch {
            Branch::Named(name) => Self {
                kind: "branch",
                name: Some(name.clone()),
            },
            Branch::Detached(commit) => Self {
                kind: "detached",
                name: Some(commit.clone()),
            },
            Branch::Unreadable => Self {
                kind: "unreadable",
                name: None,
            },
        }
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProjectRef {
    pub id: String,
    pub title: String,
}

#[cfg_attr(test, derive(ts_rs::TS))]
/// A linked ticket as a list row's context item names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TicketRef {
    pub reference: String,
    pub status: String,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_status: Option<ProjectStatusRef>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Doing {
    pub label: String,
    pub since: String,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Steering {
    pub available: bool,
    pub images_refused: bool,
    pub effect: Option<String>,
    /// A steer aborts the tool the harness is running instead of joining after it.
    pub interrupts_tools: bool,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Queued {
    pub id: String,
    pub text: String,
    pub editing: bool,
    #[cfg_attr(test, ts(as = "Option<_>", optional))]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<ChatAttachment>,
    /// It was sent to steer the running turn and the harness did not take it: why, as
    /// the host recorded it. The card says "Couldn't steer; queued".
    pub refused_steer: Option<String>,
    /// A Design sent it: it is taken back and changed there, not edited here.
    pub from_design: bool,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CodexAccountView {
    pub id: uuid::Uuid,
    pub name: String,
    pub can_restore: bool,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ContinuedFromView {
    pub chat_id: String,
    pub title: String,
    pub message_id: String,
    /// `"active"`, `"archived"`, or `"trashed"`, keeping the right list scope when opened.
    pub retention: &'static str,
    /// `false` when the source Chat is trashed or missing.
    pub available: bool,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChatState {
    pub id: String,
    pub title: String,
    pub harness: HarnessRef,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codex_account: Option<CodexAccountView>,
    pub folder: Folder,
    pub retention: &'static str,
    pub activity: &'static str,
    #[cfg_attr(test, ts(optional))]
    /// `false` while only sub-agents run: no turn does. Absent otherwise (a turn runs, or
    /// nothing does).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn_running: Option<bool>,
    #[cfg_attr(test, ts(optional))]
    /// Set while ticketd holds a note on lost sub-agents for the next message.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restart_notice: Option<RestartNotice>,
    #[cfg_attr(test, ts(optional))]
    /// RFC 3339 UTC time when the person asked ticketd to continue this Chat after a
    /// usage limit resets.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub continue_at: Option<String>,
    #[cfg_attr(test, ts(optional))]
    /// The handoff that holds this Chat, absent without one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handover: Option<Box<HandoverState>>,
    #[cfg_attr(test, ts(as = "Option<_>", optional))]
    /// Private replies nobody was given yet, without a handoff to hold them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub waiting_replies: Vec<WaitingReplyView>,
    #[cfg_attr(test, ts(optional))]
    /// The Agent responsible for a Chat that was handed over.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_name: Option<String>,
    #[cfg_attr(test, ts(as = "Option<_>", optional))]
    /// They are on another Harness than their profile names, in this Chat only.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub for_this_chat_only: bool,
    #[cfg_attr(test, ts(optional, type = "number"))]
    /// Present in a Chat that was handed over: how many messages came since, which is
    /// all a fresh session is given by itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub messages_since_handover: Option<usize>,
    #[cfg_attr(test, ts(optional))]
    /// The earlier Chat and message this Chat branched from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub continued_from: Option<ContinuedFromView>,
    #[cfg_attr(test, ts(as = "Option<_>", optional))]
    /// Main-lane turn-starting user message IDs that can open a new branched Chat.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub editable_message_ids: Vec<String>,
    pub problem: Option<Problem>,
    #[cfg_attr(test, ts(optional))]
    /// A storage failure when another problem already has the main notice.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub storage_problem: Option<Problem>,
    pub doing: Option<Doing>,
    /// Working while the harness session opens: "resume" or "start".
    pub opening: Option<&'static str>,
    pub catching_up: bool,
    pub steering: Steering,
    /// Stop was asked for and the harness has not ended the turn; Stop waits. Not set
    /// once the wait ran out unconfirmed, so Stop can be asked for again.
    pub stopping: bool,
    #[cfg_attr(test, ts(as = "Option<_>", optional))]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub saving_history: bool,
    #[cfg_attr(test, ts(as = "Option<_>", optional))]
    /// Stop can retry cleanup after the Chat goes idle.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub can_retry_stop: bool,
    pub links: Vec<LinkedRecord>,
    pub queue: Vec<Queued>,
    /// Messages a handoff left waiting; none goes out by itself.
    #[cfg_attr(test, ts(as = "Option<_>", optional))]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<HeldMessage>,
    pub queue_paused: bool,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workflow_guide: Option<ticketd_core::ChatWorkflowGuideStatus>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workflow_guide_source: Option<ticketd_core::EffectiveGuideSource>,
    /// How full the live session's context window is, when the harness reported it.
    pub context: Option<ContextView>,
    /// The live session's settings, when the harness reported them.
    pub settings: Option<SettingsView>,
    /// The last turn ended after the person last saw the Chat, or they marked it unread.
    pub unseen: bool,
    pub muted: bool,
    #[cfg_attr(test, ts(as = "Option<_>", optional))]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// There is something to type into: the Chat is not in trash, and neither its
    /// folder nor its session is gone.
    pub has_composer: bool,
    #[cfg_attr(test, ts(as = "Option<_>", optional))]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub automation_ended_without_work: bool,
    /// The last transcript item the person had in view: the New marker goes after it.
    pub read_through: Option<String>,
    /// Linked records now in the trash: a mention of one reads "(in Trash)".
    pub trashed_links: Vec<String>,
    /// The slash commands the live session's harness lists, for the `/` menu.
    pub commands: Vec<CommandView>,
    /// Every sub-agent of the Chat, oldest first: the one place a sub-agent's title, type,
    /// model, brief and latest status live. Rows and items name one by its `id`.
    pub sub_agents: Vec<SubAgentView>,
    #[cfg_attr(test, ts(as = "Option<_>", optional))]
    /// Every background task of the Chat, oldest first; absent while there is none.
    /// Rows name their owner by `SubAgentView::id` (`None`: the main agent).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub background_tasks: Vec<BackgroundTaskView>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
/// One background task of a Chat (shell command, monitor, MCP task, workflow, long-running
/// process), as the screens read it. Contract: `bg-tasks/contract.md`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackgroundTaskView {
    /// Stable within the Chat; what a Step badge and the log tab name.
    pub id: String,
    pub native_id: String,
    /// `command`, `monitor`, `mcp_task`, `workflow`, `daemon` or `other`.
    pub kind: &'static str,
    /// `running`, `completed`, `failed`, `stopped` or `lost`.
    pub state: &'static str,
    #[cfg_attr(test, ts(optional))]
    /// `SubAgentView::id` of the owning sub-agent; absent for the main agent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[cfg_attr(test, ts(optional))]
    /// The Step that started it (`Item::Step` id), when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_id: Option<String>,
    pub title: String,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[cfg_attr(test, ts(optional))]
    /// `person`, `ticketd`, `main_agent` or `harness`, when `state` is `stopped`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stopped_by: Option<&'static str>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<String>,
    pub started_at: String,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<String>,
    #[cfg_attr(test, ts(optional))]
    /// Milliseconds the task ran (live: until the view was built).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<u64>,
    /// One Stop button is offered: running and the harness can stop one task.
    pub stoppable: bool,
    /// The log tab has output to show.
    pub output_available: bool,
    /// `rpc` (stored by ticketd), `file` (Claude `output_file`, read bounded) or `none`.
    pub output_source: &'static str,
    #[cfg_attr(test, ts(optional))]
    /// Claude's recorded log path: shown in the log footer, never read through this field.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_file: Option<String>,
    #[cfg_attr(test, ts(optional))]
    /// The exit code the harness reported, when it did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[cfg_attr(test, ts(optional))]
    /// The Harness that ran it, when that is not the one the Chat is on now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub harness_name: Option<String>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
/// The sub-agents that lost contact when ticketd quit, until the person's next message
/// tells the harness. `resume`: the harness can resume them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RestartNotice {
    pub sub_agents: Vec<String>,
    #[cfg_attr(test, ts(as = "Option<_>", optional))]
    /// `BackgroundTaskView::id`s that lost contact; absent when none did.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub background_tasks: Vec<String>,
    pub resume: bool,
}

#[cfg_attr(test, derive(ts_rs::TS))]
/// One sub-agent of a Chat, as the screens read it. Title, type and model are worded from
/// what the harness said, each time the view is built.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SubAgentView {
    /// The harness's own ID for it, which is also what `owner` and `parent` name.
    pub id: String,
    pub native_id: String,
    #[cfg_attr(test, ts(optional))]
    /// The sub-agent that started it; absent when the main agent did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub title: String,
    #[cfg_attr(test, ts(optional))]
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Where its latest run stands: `running`, `completed`, `failed`, `stopped` or `lost`.
    pub status: &'static str,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stopped_by: Option<&'static str>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<String>,
    #[cfg_attr(test, ts(optional))]
    /// Why its latest run failed, when `status` is `failed` and the harness reported a reason.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[cfg_attr(test, ts(optional))]
    /// The finished sub-agent's last complete answer, when reported.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    pub started_at: String,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<String>,
    pub runs: usize,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_step: Option<String>,
    /// Both absent while Steps it ran before the history shown are still being counted.
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steps_count: Option<usize>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files_changed: Option<usize>,
    #[cfg_attr(test, ts(optional))]
    /// Working folder reported by the sub-agent's steps, only when it differs from the Chat's folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[cfg_attr(test, ts(as = "Option<_>", optional))]
    /// Files changed by this sub-agent, derived from its file records and completed edit steps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileView>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<SubAgentUsage>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brief: Option<BriefView>,
    /// Whether it runs in the background (so the main agent can keep working beside it).
    #[serde(default)]
    pub background: bool,
    pub capabilities: SubAgentCapabilities,
    #[serde(default)]
    pub linked_tickets: Vec<SubAgentLinkedTicket>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, Serialize)]
pub struct SubAgentUsage {
    pub total_tokens: u64,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BriefView {
    #[cfg_attr(test, ts(optional))]
    /// What it was asked; absent when the harness does not say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// `main_agent`, or `sub_agent` (the one `parent` names).
    pub source: &'static str,
}

#[cfg_attr(test, derive(ts_rs::TS))]
/// What the Chat's harness lets ticketd show of its sub-agents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SubAgentCapabilities {
    pub brief: bool,
    pub text: bool,
    pub reasoning: bool,
    pub model: bool,
    pub usage: bool,
    pub end: bool,
    pub stop: bool,
    pub resume: bool,
    pub direct_message: bool,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommandView {
    /// Without its slash: "review".
    pub name: String,
    pub description: Option<String>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LinkedSubAgentView {
    pub id: String,
    pub title: String,
    pub status: &'static str,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Summary {
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub today_answer: Option<TodayAnswer>,
    pub id: String,
    pub title: String,
    pub harness_id: String,
    pub harness_name: String,
    pub folder_name: Option<String>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub turn_running: bool,
    pub tracked_main_turn: bool,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub today_todo_id: Option<String>,
    #[cfg_attr(test, ts(as = "Option<_>", optional))]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub planning: bool,
    #[cfg_attr(test, ts(as = "Option<_>", optional))]
    /// Its question is a handoff that waits for the person: to review, or not confirmed.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub handoff_waits: bool,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_ticket_title: Option<String>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_agent_name: Option<String>,
    #[cfg_attr(test, ts(as = "Option<_>", optional))]
    /// The Agent is on another Harness than their profile names, in this Chat only.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub for_this_chat_only: bool,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn_started_at: Option<String>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub continue_at: Option<String>,
    pub legacy_ticket_request: Option<ChatInteractionKind>,
    pub first_ticket: Option<String>,
    /// The Chat's Project, as the header names its folder's Project.
    pub project: Option<ProjectRef>,
    /// The linked tickets, in link order.
    pub tickets: Vec<TicketRef>,
    pub retention: &'static str,
    pub activity: &'static str,
    pub needs_you: bool,
    pub problem: Option<ChatProblemKind>,
    /// `problem` is why the last turn stopped, not a condition observed now.
    pub problem_past: bool,
    pub interruption: Option<&'static str>,
    /// The first change the agent made in ticketd in its latest turn.
    pub first_change: Option<ChatAgentChange>,
    pub preview: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    /// The ranked status every Chat surface shows (spec 21.3).
    pub status: Status,
    #[cfg_attr(test, ts(optional))]
    /// The current Main Chat Step, when the harness reports one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_step: Option<String>,
    /// When the usage limit behind the Chat's problem resets, in seconds since the Unix epoch.
    #[cfg_attr(test, ts(as = "Option<u32>", optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit_resets_at: Option<i64>,
    pub muted: bool,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sub_agent: Option<LinkedSubAgentView>,
    #[cfg_attr(test, ts(as = "Option<_>", optional))]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    #[cfg_attr(test, ts(as = "Option<_>", optional))]
    /// Running monitor and daemon tasks: a quiet count beside Done or Idle, never a status.
    #[serde(skip_serializing_if = "is_zero")]
    pub quiet_tasks: usize,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TodayAnswer {
    pub turn: String,
    pub ended_at: String,
    pub background_failed: bool,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

/// The history a fresh session was started with. It is known only for the run of
/// ticketd that started the session; the core does not store it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FreshHistory {
    /// The session item this describes is the first one recorded after this position.
    pub after: i64,
    pub history: &'static str,
    pub count: usize,
}

/// What the Chat's own record does not say and the workspace has to be asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Surroundings {
    pub local_codex_name: Option<String>,
    pub folder_missing: bool,
    pub automation_ended_without_work: bool,
    /// The other Chats that use the same folder.
    pub shared_with: Vec<SharedChat>,
    pub links: Vec<LinkedRecord>,
    /// The first line of the Chat's first message, read only when its title could
    /// have been cut from it (`title_may_be_cut`).
    pub first_line: Option<String>,
    pub queue: Vec<Queued>,
    /// Messages a handoff left waiting, which the person sends by hand.
    pub held: Vec<HeldMessage>,
    pub frozen_workflow_guide: ticketd_core::ChatWorkflowGuideView,
    pub project: Option<ProjectRef>,
    /// Read only for an open Chat; list rows do not show it.
    pub branch: Option<Branch>,
    /// The failed turn after which the person checked the harness again and it was
    /// usable; its failure is no longer told as a problem.
    pub checked_turn: Option<String>,
    /// Ids of linked records now in the trash.
    pub trashed_links: Vec<String>,
    /// Ids of the background tasks that lost contact when ticketd quit and that no message
    /// has told the harness about yet.
    pub background_restart_notice: Vec<String>,
    /// Tickets linked to each sub-agent, keyed by sub-agent `native_id` in link order.
    pub sub_agent_links: HashMap<String, Vec<SubAgentLinkedTicket>>,
    /// Source Chat and message when this Chat branched from an earlier message.
    pub continued_from: Option<ContinuedFromView>,
    /// Turn-starting user message IDs that currently offer Edit.
    pub editable_message_ids: Vec<String>,
    /// The open handoff as saved.
    pub handover: Option<Box<HandoverState>>,
    /// Who an accepted handoff left responsible.
    pub handed_to: Option<ticketd_core::ChatResponsible>,
    /// Read only for an open Chat, for its fresh-session dialog.
    pub messages_since_handover: Option<usize>,
    /// Replies that wait; an open handoff carries them itself.
    pub waiting_replies: Vec<WaitingReplyView>,
}

/// A submission waiting for the person's decision about whether it arrived.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Uncertain {
    id: String,
    position: i64,
    /// Why the resend they asked for was not accepted, when that is how it came back.
    refused: Option<String>,
    text: String,
}

/// What a view has to remember from the history it has seen, because a change names
/// one record and says nothing about the others it affects.
#[derive(Debug, Clone, Default)]
pub struct Tracker {
    last_turn: Option<ChatTurn>,
    /// Where the Chat last changed hands: a Turn before this says nothing about it now,
    /// neither that it stopped at a limit nor that it can be continued.
    handed_over_at: i64,
    /// Which Harness ran each Turn, to read and name what it did.
    harnesses: TurnHarnesses,
    /// The latest note that the person stopped sub-agents with no turn running: where it
    /// stands in the history and how many.
    sub_agents_stopped: Option<(i64, i64)>,
    /// Every submission whose delivery the person has to decide about, in the order this
    /// view noted them (not necessarily history order).
    /// Settling one removes only that message; the Chat offers the latest remaining one,
    /// the same one a fresh read of the history finds.
    uncertain: Vec<Uncertain>,
    /// Requests stored as pending; whether one can be answered is the host's live state.
    pending: HashMap<String, ChatInteraction>,
    /// What the person decided about the approval asked for each tool call, by tool id.
    decided: Decided,
    /// The latest turn's tool calls, to show again when an approval for one is decided.
    turn_tools: HashMap<String, TrackedTool>,
    /// The turn `turn_tools` tracks.
    turn_tools_turn: Option<String>,
    /// Tool calls whose approval was just decided, to show again with the decision.
    refold: Vec<String>,
    /// Assistant messages that are not complete; they stop streaming when their turn ends.
    open: HashMap<String, ChatMessage>,
    last_response: Option<String>,
    /// What the agent changed in ticketd in the latest turn that changed anything, by the
    /// record of each call (a call shown again replaces its own).
    changes: Vec<(String, Vec<ChatAgentChange>)>,
    /// The turn `changes` were made in.
    changes_turn: Option<String>,
    /// What the agent changed in each turn, by call and by the segment of the turn the
    /// call ran in, to net each segment's records row.
    turn_changes: HashMap<String, Vec<CallChanges>>,
    /// How many steers each turn has taken: a steer starts the turn's next segment.
    steers: HashMap<String, usize>,
    /// The steering messages already counted; one shown again is not a second steer.
    steer_messages: HashSet<String>,
    updated_at: Option<String>,
    /// Reasoning, plan and files records of the latest turn: how they read depends on
    /// whether it still runs.
    reports: HashMap<String, ChatTool>,
    /// The turn `reports` tracks.
    reports_turn: Option<String>,
    /// Every sub-agent of the Chat with its runs, oldest first. A run row names its
    /// sub-agent here, and a Step finds the run it ran in by where it was recorded.
    sub_agents: Vec<ChatSubAgent>,
    /// Parsed JSON fields of each sub-agent's `payload`, keyed by `native_id`, refreshed
    /// only when a sub-agent is inserted or its `payload` changes.
    sub_agent_payloads: HashMap<String, ParsedSubAgentPayload>,
    /// Every background task of the Chat, oldest first.
    background_tasks: Vec<ChatBackgroundTask>,
    /// The Steps sub-agents ran, by tool id: they are kept apart from the main agent's
    /// turn, and read again when their run ends.
    sub_agent_tools: HashMap<String, TrackedTool>,
    /// Secondary owner index of `sub_agent_tools` ids, keyed by sub-agent `native_id`.
    sub_agent_tool_ids_by_owner: HashMap<String, HashSet<String>>,
    /// Only the sub-agent tool calls that mutated ticketd records, keyed by sub-agent id.
    sub_agent_changes: HashMap<String, Vec<ChatTool>>,
    /// Earlier Step evidence contributes to counts without reopening transcript rows,
    /// grouped by sub-agent `native_id` and deduplicated against `sub_agent_tools`.
    older_sub_agent_tools_by_owner: HashMap<String, Vec<ChatTool>>,
    /// Fast membership set of tool ids stored in `older_sub_agent_tools_by_owner`.
    older_sub_agent_tool_ids: HashSet<String>,
    /// Each sub-agent's latest complete assistant message `(position, text)`.
    sub_agent_results: HashMap<String, (i64, String)>,
    /// Set while the Steps before this position are still being read: what a sub-agent that
    /// began before it did is not known yet.
    pub(crate) steps_unread_before: Option<i64>,
    /// What each finished Step of a sub-agent adds to its row, by tool id. The row is told
    /// again on every change of the Chat, and reading a Step's input is most of that work.
    step_tallies: HashMap<String, StepTally>,
    /// Cached telemetry for finished sub-agents, invalidated when their tools or starter
    /// metadata change or when `tallied_in` changes.
    sub_agent_telemetry: HashMap<String, CachedSubAgentTelemetry>,
    /// Sub-agent ids whose cached telemetry must be recomputed on the next `tally_steps`.
    dirty_sub_agents: HashSet<String>,
    /// Sub-agent tool ids not yet checked into `step_tallies` (or still running).
    untallied_tools: HashSet<String>,
    /// The Chat folder the tallies name files from.
    tallied_in: String,
}

#[derive(Debug, Clone)]
struct ParsedSubAgentPayload {
    title: String,
    kind: Option<String>,
    prompt: Option<String>,
    usage: Option<SubAgentUsage>,
    model: Option<String>,
    model_name: Option<String>,
}

impl ParsedSubAgentPayload {
    fn parse(raw: &str) -> Self {
        let payload = serde_json::from_str::<serde_json::Value>(raw).ok();
        let said_non_empty = |key: &str| {
            payload
                .as_ref()
                .and_then(|value| value.get(key))
                .and_then(serde_json::Value::as_str)
                .filter(|said| !said.trim().is_empty())
                .map(str::to_owned)
        };
        let said_raw = |key: &str| {
            payload
                .as_ref()
                .and_then(|value| value.get(key))
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        };
        let title = payload
            .as_ref()
            .and_then(ticketd_core::sub_agent_title)
            .unwrap_or_else(|| "Sub-agent".to_owned());
        let usage = payload
            .as_ref()
            .and_then(|value| value.get("usage"))
            .and_then(|value| serde_json::from_value(value.clone()).ok());
        Self {
            title,
            kind: said_non_empty("subagent_type"),
            prompt: said_non_empty("prompt"),
            usage,
            model: said_raw("model"),
            model_name: said_raw("model_name"),
        }
    }
}

#[derive(Debug, Clone, Default)]
struct CachedSubAgentTelemetry {
    steps: usize,
    files_changed: usize,
    files: Vec<FileView>,
    folder: Option<String>,
}

/// What one Step adds to its sub-agent's row and Details rail.
#[derive(Debug, Clone, Default)]
struct StepTally {
    /// Whether it is work the agent did, not a record the host keeps about its run.
    is_step: bool,
    steps: usize,
    files: Vec<std::path::PathBuf>,
    file_entries: Vec<(std::path::PathBuf, FileView, bool)>,
    working_dir: Option<String>,
}

/// The Steps sub-agents ran before a view's history, read aside from the view.
pub(crate) struct OlderSteps {
    tools: Vec<ChatTool>,
    tallies: HashMap<String, StepTally>,
    /// The Chat folder the tallies name files from.
    tallied_in: String,
}

impl OlderSteps {
    pub(crate) fn read(mut tools: Vec<ChatTool>, chat: &Chat, harnesses: &TurnHarnesses) -> Self {
        let mut tallies = HashMap::new();
        for tool in &mut tools {
            if tool.state != ChatToolState::Running {
                let harness = harnesses.of(tool.turn_id.as_deref(), tool.position, &chat.harness);
                tallies.insert(tool.id.clone(), StepTally::read(tool, chat, harness));
                // `StepTally::read` never reads tool output.
                tool.output = None;
            }
        }
        Self {
            tools,
            tallies,
            tallied_in: chat.execution_folder.clone(),
        }
    }
}

impl StepTally {
    fn read(tool: &ChatTool, chat: &Chat, harness: &str) -> Self {
        use ticketd_chat_host::records::{self, FilesRecord};

        #[cfg(test)]
        note_step_tally_read();
        let folder = &chat.execution_folder;
        let normalized = |file: &str| {
            std::path::Path::new(&shown_path(file, folder, None))
                .components()
                .filter(|component| *component != std::path::Component::CurDir)
                .collect::<std::path::PathBuf>()
        };
        if let Some(report) =
            records::read::<FilesRecord>(&tool.name, records::FILES_RECORD_NAME, &tool.input)
        {
            let mut files = Vec::new();
            let mut file_entries = Vec::with_capacity(report.files.len());
            for file in &report.files {
                let key = normalized(&file.path);
                let entry = FileView {
                    path: shown_path(&file.path, folder, None),
                    open_path: chat_reports::absolute(&file.path, folder),
                    kind: file.kind.clone(),
                    from: file
                        .from
                        .as_deref()
                        .map(|from| shown_path(from, folder, None)),
                    added_lines: file.added_lines,
                    removed_lines: file.removed_lines,
                    confirmed: file.confirmed,
                };
                if file.confirmed {
                    files.push(key.clone());
                }
                file_entries.push((key, entry, true));
            }
            return Self {
                is_step: false,
                steps: 0,
                files,
                file_entries,
                working_dir: None,
            };
        }
        if tool.name == records::REASONING_RECORD_NAME || tool.name == AGENT_CHANGES_RECORD_NAME {
            return Self::default();
        }
        let actions = read_tool_steps(
            harness,
            ToolEvidence {
                name: &tool.name,
                input: &tool.input,
                output: None,
                state: tool.state,
                working_directory: folder,
            },
        );
        let steps = actions.len();
        let mut working_dir = None;
        for action in &actions {
            let dir = action
                .command
                .as_ref()
                .and_then(|command| command.working_directory.as_deref())
                .or(match &action.action {
                    StepAction::Run(RunAction::CommandUnavailable {
                        working_directory: Some(dir),
                        ..
                    }) => Some(dir.as_str()),
                    _ => None,
                });
            if let Some(dir) = dir.map(str::trim).filter(|dir| !dir.is_empty()) {
                working_dir = Some(dir.to_owned());
            }
        }
        let mut files = Vec::new();
        let mut file_entries = Vec::new();
        if tool.state == ChatToolState::Completed {
            for action in actions {
                let (kind, paths, added_lines, removed_lines) = match action.action {
                    StepAction::Edit {
                        targets: FileTargets::Paths(paths),
                        counts,
                    } => ("modified", paths, counts.added, counts.removed),
                    StepAction::Create {
                        targets: FileTargets::Paths(paths),
                        counts,
                    } => ("added", paths, counts.added, counts.removed),
                    StepAction::Delete { paths, counts } => {
                        ("deleted", paths, counts.added, counts.removed)
                    }
                    _ => continue,
                };
                let single = paths.len() == 1;
                for raw_path in paths {
                    let key = normalized(&raw_path);
                    files.push(key.clone());
                    let entry = FileView {
                        path: shown_path(&raw_path, folder, None),
                        open_path: chat_reports::absolute(&raw_path, folder),
                        kind: kind.to_owned(),
                        from: None,
                        added_lines: single.then_some(added_lines).flatten(),
                        removed_lines: single.then_some(removed_lines).flatten(),
                        confirmed: true,
                    };
                    file_entries.push((key, entry, false));
                }
            }
        }
        Self {
            is_step: true,
            steps,
            files,
            file_entries,
            working_dir,
        }
    }
}

#[cfg(test)]
thread_local! {
    static STEP_TALLY_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn note_step_tally_read() {
    STEP_TALLY_READS.with(|count| count.set(count.get() + 1));
}

#[cfg(test)]
fn take_step_tally_reads() -> usize {
    STEP_TALLY_READS.with(|count| count.replace(0))
}

#[derive(Debug, Clone)]
struct TrackedTool {
    tool: ChatTool,
    steps: Option<Vec<Step>>,
}

/// What one ticketd call changed, and the segment of its turn it ran in.
#[derive(Debug, Clone)]
struct CallChanges {
    tool_id: String,
    segment: usize,
    changes: Vec<ChatAgentChange>,
}

/// How user input that was submitted at least once, or that the host holds to send,
/// reads. The core decides where it stands, from every attempt, the person's decisions
/// and the host's hold together. Input only in the queue has no row.
fn delivery(message: &ChatMessage, live: &ChatLive) -> Option<&'static str> {
    let held = live.sending.contains(&message.id);
    if message.attempts.is_empty() && !held {
        return None;
    }
    Some(match message.standing_while(held) {
        ChatInputStanding::Sending => "sending",
        ChatInputStanding::Delivered => "delivered",
        // The person set it aside; whether it arrived is still unknown.
        ChatInputStanding::SetAside => "set_aside",
        // Also after a refused resend: the earlier attempt may still have arrived.
        ChatInputStanding::AwaitsDecision => "uncertain",
        // Back in the queue; the row stays so the attempt is not hidden.
        ChatInputStanding::Queued => "not_sent",
    })
}

/// Why the resend the person asked for did not happen, when the message awaits their
/// decision because of that.
fn refused_resend(message: &ChatMessage) -> Option<String> {
    let last = message.attempts.last()?;
    matches!(
        last.delivery,
        ChatDelivery::NotDelivered | ChatDelivery::Rejected
    )
    .then(|| last.detail.clone().unwrap_or("no reason given".to_owned()))
}

impl Tracker {
    pub fn from_items(items: &[ChatItem]) -> Self {
        let mut tracker = Self::default();
        for item in items {
            tracker.note(item);
        }
        tracker
    }

    /// A tracker for a snapshot: its items, and every sub-agent of the Chat, which an
    /// item names even when the record is older than the items read.
    pub fn from_snapshot(items: &[ChatItem], sub_agents: &[ChatSubAgent]) -> Self {
        let mut tracker = Self::from_items(items);
        tracker.sub_agents = sub_agents.to_vec();
        tracker.sub_agent_payloads = sub_agents
            .iter()
            .map(|record| {
                (
                    record.native_id.clone(),
                    ParsedSubAgentPayload::parse(&record.payload),
                )
            })
            .collect();
        tracker
    }

    /// The Harness of every Turn of the Chat, also of those older than the items read.
    pub fn with_turn_harnesses(mut self, harnesses: &TurnHarnesses) -> Self {
        self.harnesses.merge(harnesses);
        self
    }

    /// The Harness that did what stands at `position` of the Chat's history.
    fn harness_at<'a>(&'a self, turn_id: Option<&str>, position: i64, chat: &'a Chat) -> &'a str {
        self.harnesses.of(turn_id, position, &chat.harness)
    }

    fn turn_harness<'a>(&'a self, turn: &ChatTurn, chat: &'a Chat) -> &'a str {
        self.harness_at(Some(&turn.id), turn.position, chat)
    }

    pub(crate) fn include_earlier<'a>(
        &mut self,
        items: impl IntoIterator<Item = &'a ChatItem>,
        start: Option<i64>,
    ) {
        let mut rebuilt = Self {
            harnesses: std::mem::take(&mut self.harnesses),
            ..Self::default()
        };
        for item in items {
            rebuilt.note(item);
        }
        // The Steps read so far still read the same; only the ones the page brings are new.
        rebuilt.step_tallies = std::mem::take(&mut self.step_tallies);
        rebuilt.tallied_in = std::mem::take(&mut self.tallied_in);
        rebuilt.sub_agents = std::mem::take(&mut self.sub_agents);
        rebuilt.sub_agent_payloads = std::mem::take(&mut self.sub_agent_payloads);
        rebuilt.background_tasks = std::mem::take(&mut self.background_tasks);
        rebuilt.older_sub_agent_tools_by_owner =
            std::mem::take(&mut self.older_sub_agent_tools_by_owner);
        rebuilt.older_sub_agent_tool_ids.clear();
        rebuilt.steps_unread_before = self.steps_unread_before.and(start);
        rebuilt.older_sub_agent_tools_by_owner.retain(|_, tools| {
            tools.retain(|tool| {
                let keep = start.is_some_and(|start| tool.position < start)
                    && !rebuilt.sub_agent_tools.contains_key(&tool.id);
                if keep {
                    rebuilt.older_sub_agent_tool_ids.insert(tool.id.clone());
                }
                keep
            });
            !tools.is_empty()
        });
        rebuilt.sub_agent_telemetry.clear();
        rebuilt.dirty_sub_agents.extend(
            rebuilt
                .sub_agents
                .iter()
                .map(|record| record.native_id.clone()),
        );
        rebuilt.untallied_tools.extend(
            rebuilt
                .older_sub_agent_tools_by_owner
                .values()
                .flatten()
                .filter(|tool| {
                    tool.state == ChatToolState::Running
                        || !rebuilt.step_tallies.contains_key(&tool.id)
                })
                .map(|tool| tool.id.clone()),
        );
        // A live text delta can reach the view before its first stored checkpoint.
        rebuilt.open.extend(std::mem::take(&mut self.open));
        rebuilt.refold.clear();
        *self = rebuilt;
    }

    /// Reads the finished sub-agent Steps not read yet, so telling the Chat's state again
    /// reads only what changed. Returns `true` when step tallies or cached sub-agent
    /// telemetry changed.
    pub(crate) fn tally_steps(&mut self, chat: &Chat) -> bool {
        let mut changed = false;
        if self.tallied_in != chat.execution_folder {
            changed = true;
            self.tallied_in.clone_from(&chat.execution_folder);
            self.step_tallies.clear();
            self.sub_agent_telemetry.clear();
            self.dirty_sub_agents.extend(
                self.sub_agents
                    .iter()
                    .map(|record| record.native_id.clone()),
            );
            self.untallied_tools
                .extend(self.sub_agent_tools.keys().cloned());
            self.untallied_tools.extend(
                self.older_sub_agent_tools_by_owner
                    .values()
                    .flatten()
                    .map(|tool| tool.id.clone()),
            );
        }
        if !self.untallied_tools.is_empty() {
            let pending = std::mem::take(&mut self.untallied_tools);
            let mut older_by_id: Option<HashMap<&str, &ChatTool>> = None;
            for tool_id in pending {
                let tool = self
                    .sub_agent_tools
                    .get(&tool_id)
                    .map(|kept| &kept.tool)
                    .or_else(|| {
                        if !self.older_sub_agent_tool_ids.contains(&tool_id) {
                            return None;
                        }
                        older_by_id
                            .get_or_insert_with(|| {
                                self.older_sub_agent_tools_by_owner
                                    .values()
                                    .flatten()
                                    .map(|tool| (tool.id.as_str(), tool))
                                    .collect()
                            })
                            .get(tool_id.as_str())
                            .copied()
                    });
                let Some(tool) = tool else {
                    continue;
                };
                if tool.state == ChatToolState::Running {
                    self.untallied_tools.insert(tool_id);
                    if let ChatOwner::SubAgent { native_id } = &tool.owner {
                        self.dirty_sub_agents.insert(native_id.clone());
                    }
                    continue;
                }
                if let std::collections::hash_map::Entry::Vacant(entry) =
                    self.step_tallies.entry(tool_id)
                {
                    let harness =
                        self.harnesses
                            .of(tool.turn_id.as_deref(), tool.position, &chat.harness);
                    entry.insert(StepTally::read(tool, chat, harness));
                    changed = true;
                    if let ChatOwner::SubAgent { native_id } = &tool.owner {
                        self.dirty_sub_agents.insert(native_id.clone());
                    }
                }
            }
        }
        if self.dirty_sub_agents.is_empty() {
            return changed;
        }
        let dirty = std::mem::take(&mut self.dirty_sub_agents);
        let mut finished_dirty: Vec<usize> = Vec::new();
        for (index, record) in self.sub_agents.iter().enumerate() {
            if !dirty.contains(record.native_id.as_str()) {
                continue;
            }
            if record
                .latest()
                .is_some_and(|run| run.state == ChatSubAgentState::Running)
            {
                if self.sub_agent_telemetry.remove(&record.native_id).is_some() {
                    changed = true;
                }
                self.dirty_sub_agents.insert(record.native_id.clone());
            } else {
                finished_dirty.push(index);
            }
        }
        if finished_dirty.is_empty() {
            return changed;
        }
        let starters: HashSet<&str> = self
            .sub_agents
            .iter()
            .flat_map(|record| {
                record
                    .tool_id
                    .iter()
                    .chain(record.runs.iter().filter_map(|run| run.tool_id.as_ref()))
            })
            .map(String::as_str)
            .collect();
        for index in finished_dirty {
            let record = &self.sub_agents[index];
            let tools = self.tools_for_sub_agent(&record.native_id);
            if tools.is_empty() {
                if self.sub_agent_telemetry.remove(&record.native_id).is_some() {
                    changed = true;
                }
                continue;
            }
            if tools
                .iter()
                .any(|tool| tool.state == ChatToolState::Running)
            {
                if self.sub_agent_telemetry.remove(&record.native_id).is_some() {
                    changed = true;
                }
                self.dirty_sub_agents.insert(record.native_id.clone());
                continue;
            }
            let telemetry = self
                .compute_sub_agent_telemetry(chat, record, &tools, &starters)
                .0;
            self.sub_agent_telemetry
                .insert(record.native_id.clone(), telemetry);
            changed = true;
        }
        changed
    }

    fn tools_for_sub_agent(&self, native_id: &str) -> Vec<&ChatTool> {
        let mut tools = Vec::new();
        if let Some(ids) = self.sub_agent_tool_ids_by_owner.get(native_id) {
            tools.extend(
                ids.iter()
                    .filter_map(|id| self.sub_agent_tools.get(id).map(|kept| &kept.tool)),
            );
        }
        if let Some(older) = self.older_sub_agent_tools_by_owner.get(native_id) {
            tools.extend(older.iter());
        }
        tools
    }

    /// Adds the Steps that ran before the history. The history can have reached some of them
    /// while they were read: it has the newer ones.
    pub(crate) fn include_older_steps(&mut self, mut older: OlderSteps, start: Option<i64>) {
        older
            .tools
            .retain(|tool| start.is_some_and(|start| tool.position < start));
        if self.tallied_in == older.tallied_in {
            older
                .tallies
                .retain(|id, _| !self.sub_agent_tools.contains_key(id));
            self.step_tallies.extend(older.tallies);
        }
        self.older_sub_agent_tools_by_owner.clear();
        self.older_sub_agent_tool_ids.clear();
        for tool in older.tools {
            if let ChatOwner::SubAgent { native_id } = &tool.owner {
                self.dirty_sub_agents.insert(native_id.clone());
                if self.sub_agent_tools.contains_key(&tool.id) {
                    continue;
                }
                if tool.state == ChatToolState::Running || !self.step_tallies.contains_key(&tool.id)
                {
                    self.untallied_tools.insert(tool.id.clone());
                }
                self.older_sub_agent_tool_ids.insert(tool.id.clone());
                self.older_sub_agent_tools_by_owner
                    .entry(native_id.clone())
                    .or_default()
                    .push(tool);
            }
        }
        self.sub_agent_telemetry.clear();
        self.steps_unread_before = None;
    }

    /// Starts from every background task of the Chat.
    pub fn with_background_tasks(mut self, tasks: &[ChatBackgroundTask]) -> Self {
        self.background_tasks = tasks.to_vec();
        self
    }

    /// A background task's record changed.
    pub fn note_background_task(&mut self, record: &ChatBackgroundTask) {
        match self
            .background_tasks
            .iter_mut()
            .find(|kept| kept.id == record.id)
        {
            Some(kept) => *kept = record.clone(),
            None => self.background_tasks.push(record.clone()),
        }
        // A record can also move: an ID used again is a new task under the old ID.
        self.background_tasks.sort_by_key(|task| task.position);
    }

    /// The Chat's background tasks as the screens read them.
    pub fn background_task_views(&self, chat: &Chat) -> Vec<BackgroundTaskView> {
        background_task_views(
            &self.background_tasks,
            chat,
            &self.harnesses,
            chrono::Utc::now(),
        )
    }

    /// A sub-agent's record changed.
    pub fn note_sub_agent(&mut self, record: &ChatSubAgent) {
        let (starters_changed, payload_changed) = match self
            .sub_agents
            .iter_mut()
            .find(|kept| kept.native_id == record.native_id)
        {
            Some(kept) => {
                let payload_changed = kept.payload != record.payload;
                let changed = kept.tool_id != record.tool_id
                    || kept.runs.len() != record.runs.len()
                    || kept
                        .runs
                        .iter()
                        .zip(&record.runs)
                        .any(|(a, b)| a.tool_id != b.tool_id);
                *kept = record.clone();
                (changed, payload_changed)
            }
            None => {
                self.sub_agents.push(record.clone());
                (true, true)
            }
        };
        if payload_changed || !self.sub_agent_payloads.contains_key(&record.native_id) {
            self.sub_agent_payloads.insert(
                record.native_id.clone(),
                ParsedSubAgentPayload::parse(&record.payload),
            );
        }
        if starters_changed {
            self.sub_agent_telemetry.clear();
            self.dirty_sub_agents
                .extend(self.sub_agents.iter().map(|agent| agent.native_id.clone()));
        } else {
            self.sub_agent_telemetry.remove(&record.native_id);
            self.dirty_sub_agents.insert(record.native_id.clone());
        }
    }

    fn sub_agent(&self, native_id: &str) -> Option<&ChatSubAgent> {
        self.sub_agents
            .iter()
            .find(|record| record.native_id == native_id)
    }

    /// The run of `native_id` that a record at `position` of the Chat's history belongs
    /// to: the latest run followed live that began before it, or the first.
    fn run_at(&self, native_id: &str, position: i64) -> Option<&ChatSubAgentRun> {
        self.sub_agent(native_id)?.run_at(position)
    }

    /// Whether `tool` is the call that started a sub-agent, whose row tells it. A launch
    /// that is still running is taken for one before the harness announces the sub-agent
    /// (so no row for it is shown and then taken away); one that failed without ever
    /// starting one stays a Step, saying what went wrong.
    fn starts_sub_agent(&self, tool: &ChatTool, chat: &Chat) -> bool {
        let harness = self.harness_at(tool.turn_id.as_deref(), tool.position, chat);
        self.sub_agents.iter().any(|record| {
            record.tool_id.as_deref() == Some(tool.id.as_str())
                    // The main agent's `SendMessage` that resumed a run.
                    || record
                        .runs
                        .iter()
                        .any(|run| run.tool_id.as_deref() == Some(tool.id.as_str()))
        }) || (ticketd_core::harnesses::descriptor(harness)
            .is_some_and(|d| d.sub_agents.launch_tool_names.contains(&tool.name.as_str()))
            && tool.state == ChatToolState::Running)
    }

    /// What a sub-agent's run did to ticketd's records, netted by the Chat host's rule:
    /// the changes of every call of that run noted so far, with `changes` for `tool`.
    fn sub_agent_net(
        &self,
        tool: &ChatTool,
        changes: &[ChatAgentChange],
        native_id: &str,
        run: Option<&ChatSubAgentRun>,
    ) -> Vec<ChatAgentChange> {
        let target_run = run.map(|run| run.id.as_str());
        let mut calls: Vec<&ChatTool> = self
            .sub_agent_changes
            .get(native_id)
            .into_iter()
            .flatten()
            .filter(|kept| {
                kept.id != tool.id
                    && self
                        .run_at(native_id, kept.position)
                        .map(|run| run.id.as_str())
                        == target_run
            })
            .collect();
        calls.sort_by_key(|call| call.position);
        let mut all: Vec<ChatAgentChange> = calls
            .into_iter()
            .filter_map(agent_changes)
            .flatten()
            .collect();
        all.extend(changes.iter().cloned());
        attention::net_changes(&all)
    }

    /// The Steps a sub-agent ran, to read again when its run changes.
    pub fn sub_agent_steps(&self, native_id: &str) -> Vec<ChatItem> {
        let mut tools: Vec<&ChatTool> = self
            .sub_agent_tool_ids_by_owner
            .get(native_id)
            .into_iter()
            .flatten()
            .filter_map(|id| self.sub_agent_tools.get(id).map(|kept| &kept.tool))
            .collect();
        tools.sort_by_key(|tool| tool.position);
        tools.into_iter().cloned().map(ChatItem::Tool).collect()
    }

    /// The Chat's sub-agents as the screens read them.
    #[cfg(test)]
    pub fn sub_agent_views(&self, chat: &Chat, live: &ChatLive) -> Vec<SubAgentView> {
        self.sub_agent_views_with_links(chat, live, &HashMap::new())
    }

    /// The Chat's sub-agents with their linked Tickets populated in link insertion order.
    pub fn sub_agent_views_with_links(
        &self,
        chat: &Chat,
        live: &ChatLive,
        linked_tickets: &HashMap<String, Vec<SubAgentLinkedTicket>>,
    ) -> Vec<SubAgentView> {
        let cache_valid = self.tallied_in == chat.execution_folder;
        let can_use_cache = |record: &ChatSubAgent| {
            cache_valid
                && !self.dirty_sub_agents.contains(record.native_id.as_str())
                && record
                    .latest()
                    .is_some_and(|run| run.state != ChatSubAgentState::Running)
                && self.sub_agent_telemetry.contains_key(&record.native_id)
        };
        let needs_tools = self.sub_agents.iter().any(|record| !can_use_cache(record));
        let mut tools_by_owner: HashMap<&str, Vec<&ChatTool>> = HashMap::new();
        let mut starters: HashSet<&str> = HashSet::new();
        if needs_tools {
            for record in &self.sub_agents {
                if !can_use_cache(record) {
                    let tools = self.tools_for_sub_agent(&record.native_id);
                    if !tools.is_empty() {
                        tools_by_owner.insert(record.native_id.as_str(), tools);
                    }
                }
            }
            starters = self
                .sub_agents
                .iter()
                .flat_map(|record| {
                    record
                        .tool_id
                        .iter()
                        .chain(record.runs.iter().filter_map(|run| run.tool_id.as_ref()))
                })
                .map(String::as_str)
                .collect();
        }
        self.sub_agents
            .iter()
            .filter_map(|record| {
                let tickets = linked_tickets
                    .get(&record.native_id)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                let mut view = sub_agent_view(
                    record,
                    self.sub_agent_payloads.get(&record.native_id),
                    sub_agent_harness(&self.harnesses, record, chat),
                    live,
                    tickets,
                )?;
                if let Some(latest) = record.latest()
                    && latest.state == ChatSubAgentState::Completed
                    && let Some((position, text)) = self.sub_agent_results.get(&record.native_id)
                    && *position >= latest.position
                {
                    view.result = Some(text.clone());
                }
                if can_use_cache(record)
                    && let Some(cached) = self.sub_agent_telemetry.get(&record.native_id)
                {
                    view.current_step = None;
                    view.steps_count = Some(cached.steps);
                    view.files_changed = Some(cached.files_changed);
                    view.files = cached.files.clone();
                    view.folder = cached.folder.clone();
                } else if let Some(tools) = tools_by_owner.get(record.native_id.as_str()) {
                    let (cached, current_step) =
                        self.compute_sub_agent_telemetry(chat, record, tools, &starters);
                    view.current_step = current_step;
                    view.steps_count = Some(cached.steps);
                    view.files_changed = Some(cached.files_changed);
                    view.files = cached.files;
                    view.folder = cached.folder;
                }
                let began = record.runs.first().map(|run| run.position);
                if self
                    .steps_unread_before
                    .is_some_and(|start| began.is_none_or(|began| began < start))
                {
                    view.steps_count = None;
                    view.files_changed = None;
                }
                Some(view)
            })
            .collect()
    }

    fn compute_sub_agent_telemetry(
        &self,
        chat: &Chat,
        record: &ChatSubAgent,
        tools: &[&ChatTool],
        starters: &HashSet<&str>,
    ) -> (CachedSubAgentTelemetry, Option<String>) {
        let folder = &chat.execution_folder;
        let normalized = |file: &str| {
            std::path::Path::new(&shown_path(file, folder, None))
                .components()
                .filter(|component| *component != std::path::Component::CurDir)
                .collect::<std::path::PathBuf>()
        };
        let mut sorted = tools.to_vec();
        sorted.sort_by_key(|tool| tool.position);
        let mut steps = 0;
        let mut files: HashSet<std::borrow::Cow<'_, std::path::Path>> = HashSet::new();
        let mut file_entries: Vec<(FileView, bool)> = Vec::new();
        let mut file_index: HashMap<std::path::PathBuf, usize> = HashMap::new();
        let mut last_dir: Option<String> = None;
        let mut current: Option<&ChatTool> = None;
        let active = record
            .latest()
            .filter(|run| run.state == ChatSubAgentState::Running);
        let merge_file_entry = |file_index: &mut HashMap<std::path::PathBuf, usize>,
                                file_entries: &mut Vec<(FileView, bool)>,
                                key: &std::path::Path,
                                entry: FileView,
                                from_record: bool| {
            if from_record {
                if let Some(&index) = file_index.get(key) {
                    file_entries[index] = (entry, true);
                } else {
                    file_index.insert(key.to_path_buf(), file_entries.len());
                    file_entries.push((entry, true));
                }
                return;
            }
            match file_index.get(key).copied() {
                Some(index) => {
                    let (existing, existing_from_record) = &file_entries[index];
                    if !existing_from_record
                        && existing.added_lines.is_none()
                        && entry.added_lines.is_some()
                    {
                        file_entries[index] = (entry, false);
                    }
                }
                None => {
                    file_index.insert(key.to_path_buf(), file_entries.len());
                    file_entries.push((entry, false));
                }
            }
        };
        for tool in sorted {
            if starters.contains(tool.id.as_str()) {
                continue;
            }
            if let Some(tally) = self.step_tallies.get(&tool.id) {
                steps += tally.steps;
                files.extend(tally.files.iter().map(|file| file.as_path().into()));
                if let Some(dir) = &tally.working_dir {
                    last_dir = Some(dir.clone());
                }
                for (key, entry, from_record) in &tally.file_entries {
                    merge_file_entry(
                        &mut file_index,
                        &mut file_entries,
                        key,
                        entry.clone(),
                        *from_record,
                    );
                }
                continue;
            }
            if self.starts_sub_agent(tool, chat) {
                continue;
            }
            let harness = self.harness_at(tool.turn_id.as_deref(), tool.position, chat);
            let tally = StepTally::read(tool, chat, harness);
            steps += tally.steps;
            files.extend(tally.files.into_iter().map(Into::into));
            if let Some(dir) = tally.working_dir {
                last_dir = Some(dir);
            }
            for (key, entry, from_record) in tally.file_entries {
                merge_file_entry(&mut file_index, &mut file_entries, &key, entry, from_record);
            }
            if tally.is_step
                && tool.state == ChatToolState::Running
                && active.is_some_and(|run| tool.position >= run.position)
                && current.is_none_or(|last| last.position < tool.position)
                && !self.awaits(&tool.id)
            {
                current = Some(tool);
            }
        }
        let current_step = current.and_then(|tool| {
            let harness = self.harness_at(tool.turn_id.as_deref(), tool.position, chat);
            running_words(tool, harness, chat)
        });
        let folder = last_dir.and_then(|dir| {
            let shown = shown_path(&dir, folder, None);
            if shown == "." || shown.is_empty() {
                return None;
            }
            let resolved = normalized(&chat_reports::absolute(&dir, folder));
            if !folder.is_empty() && resolved == normalized(folder) {
                return None;
            }
            Some(shown)
        });
        (
            CachedSubAgentTelemetry {
                steps,
                files_changed: files.len(),
                files: file_entries.into_iter().map(|(file, _)| file).collect(),
                folder,
            },
            current_step,
        )
    }

    /// The decision the Chat offers: the latest message still waiting.
    fn offered(&self) -> Option<&Uncertain> {
        self.uncertain.iter().max_by_key(|waiting| waiting.position)
    }

    pub fn note(&mut self, item: &ChatItem) {
        match item {
            ChatItem::Turn(turn) => {
                self.harnesses.note(turn);
                if turn.position > self.handed_over_at
                    && self
                        .last_turn
                        .as_ref()
                        .is_none_or(|last| last.position <= turn.position)
                {
                    self.last_turn = Some(turn.clone());
                }
                self.touch(Some(turn.started_at.as_str()));
                self.touch(turn.ended_at.as_deref());
            }
            ChatItem::Message(message)
                if message.role == ChatRole::User && message.owner == ChatOwner::Main =>
            {
                self.uncertain.retain(|waiting| waiting.id != message.id);
                if message
                    .handover
                    .as_ref()
                    .is_some_and(|divider| divider.outcome == HandoverOutcome::Accepted)
                {
                    self.handed_over_at = self.handed_over_at.max(message.position);
                    self.last_turn
                        .take_if(|turn| turn.position < message.position);
                }
                if message.awaits_decision() {
                    self.uncertain.push(Uncertain {
                        id: message.id.clone(),
                        position: message.position,
                        refused: refused_resend(message),
                        text: message.text.clone(),
                    });
                }
                self.touch(Some(message.created_at.as_str()));
                // A steer starts the next segment of the turn it joined.
                if message
                    .attempts
                    .last()
                    .is_some_and(|attempt| attempt.intent == ChatSubmissionIntent::Steer)
                    && let Some(turn_id) = message
                        .attempts
                        .iter()
                        .rev()
                        .find_map(|attempt| attempt.turn_id.clone())
                        .or(message.turn_id.clone())
                        .or_else(|| self.last_turn.as_ref().map(|turn| turn.id.clone()))
                    && self.steer_messages.insert(message.id.clone())
                {
                    *self.steers.entry(turn_id).or_default() += 1;
                }
            }
            // A sub-agent's words are its own: they are not the Chat's last response, and
            // change nothing the turn's records say.
            ChatItem::Message(message) if message.owner != ChatOwner::Main => {
                self.touch(Some(message.created_at.as_str()));
                if message.role == ChatRole::Assistant
                    && message.complete
                    && !message.text.trim().is_empty()
                    && let ChatOwner::SubAgent { native_id } = &message.owner
                    && self
                        .sub_agent_results
                        .get(native_id)
                        .is_none_or(|(position, _)| *position <= message.position)
                {
                    self.sub_agent_results
                        .insert(native_id.clone(), (message.position, message.text.clone()));
                }
            }
            ChatItem::Message(message) => {
                self.touch(Some(message.created_at.as_str()));
                if message.complete {
                    self.open.remove(&message.id);
                    self.last_response = Some(message.text.clone());
                } else {
                    let mut checkpoint = message.clone();
                    if let Some(streamed) = self.open.get(&message.id)
                        && streamed.turn_id == message.turn_id
                        && !message.text.starts_with(&streamed.text)
                    {
                        // A committed checkpoint can arrive after a newer live delta.
                        // Take its record metadata and keep the text already shown.
                        checkpoint.text.clone_from(&streamed.text);
                    }
                    self.last_response = Some(checkpoint.text.clone());
                    self.open.insert(message.id.clone(), checkpoint);
                }
                // A change from an earlier turn is not what the Chat last did.
                if message.turn_id != self.changes_turn {
                    self.changes.clear();
                }
            }
            ChatItem::Interaction(interaction) => {
                self.touch(interaction.asked_at.as_deref());
                self.touch(interaction.resolved_at.as_deref());
                let was = self.pending.contains_key(&interaction.id);
                if interaction.state == ChatInteractionState::Pending {
                    self.pending
                        .insert(interaction.id.clone(), interaction.clone());
                } else {
                    self.pending.remove(&interaction.id);
                }
                // The step it asks about reads differently while it waits.
                let waits = interaction.state == ChatInteractionState::Pending;
                if let Some(tool_id) = &interaction.tool_id
                    && was != waits
                {
                    self.refold.push(tool_id.clone());
                }
                if let (Some(tool_id), Some(decision)) =
                    (&interaction.tool_id, approval_outcome(interaction))
                    && self.decided.get(tool_id) != Some(&decision)
                {
                    self.decided.insert(tool_id.clone(), decision);
                    self.refold.push(tool_id.clone());
                }
            }
            // A sub-agent's Step is its own: it is not one of the turn's calls, and it
            // changes nothing the turn's records, reports or approvals say.
            ChatItem::Tool(tool) if tool.owner != ChatOwner::Main => {
                self.touch(tool.started_at.as_deref());
                self.step_tallies.remove(&tool.id);
                self.untallied_tools.insert(tool.id.clone());
                if let ChatOwner::SubAgent { native_id } = &tool.owner {
                    self.sub_agent_telemetry.remove(native_id);
                    self.dirty_sub_agents.insert(native_id.clone());
                    let changes = agent_changes(tool).filter(|list| !list.is_empty());
                    if changes.is_some() {
                        let list = self.sub_agent_changes.entry(native_id.clone()).or_default();
                        match list.iter_mut().find(|kept| kept.id == tool.id) {
                            Some(kept) => *kept = tool.clone(),
                            None => list.push(tool.clone()),
                        }
                    } else if let Some(list) = self.sub_agent_changes.get_mut(native_id) {
                        list.retain(|kept| kept.id != tool.id);
                        if list.is_empty() {
                            self.sub_agent_changes.remove(native_id);
                        }
                    }
                    if self.older_sub_agent_tool_ids.remove(&tool.id)
                        && let Some(older) = self.older_sub_agent_tools_by_owner.get_mut(native_id)
                    {
                        older.retain(|kept| kept.id != tool.id);
                        if older.is_empty() {
                            self.older_sub_agent_tools_by_owner.remove(native_id);
                        }
                    }
                    self.sub_agent_tool_ids_by_owner
                        .entry(native_id.clone())
                        .or_default()
                        .insert(tool.id.clone());
                }
                self.sub_agent_tools.insert(
                    tool.id.clone(),
                    TrackedTool {
                        tool: tool.clone(),
                        steps: None,
                    },
                );
            }
            ChatItem::SubAgentRun(run) => {
                self.touch(Some(run.started_at.as_str()));
                self.touch(run.ended_at.as_deref());
                if let Some(record) = self
                    .sub_agents
                    .iter_mut()
                    .find(|record| record.native_id == run.sub_agent)
                {
                    match record.runs.iter_mut().find(|kept| kept.id == run.id) {
                        Some(kept) => *kept = run.clone(),
                        None => record.runs.push(run.clone()),
                    }
                }
                self.sub_agent_telemetry.remove(&run.sub_agent);
                self.dirty_sub_agents.insert(run.sub_agent.clone());
            }
            ChatItem::Tool(tool) if chat_reports::is_report(tool) && tool.turn_id.is_some() => {
                self.touch(tool.started_at.as_deref());
                // Only the latest turn can still be running.
                if self.reports_turn != tool.turn_id {
                    self.reports.clear();
                    self.reports_turn.clone_from(&tool.turn_id);
                }
                self.reports.insert(tool.id.clone(), tool.clone());
            }
            ChatItem::Tool(tool) => {
                self.touch(tool.started_at.as_deref());
                // The latest turn's calls are tracked by turn; a Step no turn owns (a
                // sub-agent's) is shown as it stands and tracked by nothing.
                let Some(turn_id) = &tool.turn_id else {
                    return;
                };
                if let Some(changes) = agent_changes(tool)
                    && !changes.is_empty()
                {
                    if self.changes_turn.as_ref() != Some(turn_id) {
                        self.changes.clear();
                        self.changes_turn = Some(turn_id.clone());
                    }
                    let segment = self.steers.get(turn_id).copied().unwrap_or(0);
                    let calls = self.turn_changes.entry(turn_id.clone()).or_default();
                    match calls.iter_mut().find(|call| call.tool_id == tool.id) {
                        Some(call) => call.changes.clone_from(&changes),
                        None => calls.push(CallChanges {
                            tool_id: tool.id.clone(),
                            segment,
                            changes: changes.clone(),
                        }),
                    }
                    match self.changes.iter_mut().find(|(id, _)| *id == tool.id) {
                        Some((_, kept)) => *kept = changes,
                        None => self.changes.push((tool.id.clone(), changes)),
                    }
                }
                // Only the latest turn's calls can still be asked about.
                if self.turn_tools_turn.as_deref() != Some(turn_id.as_str()) {
                    self.turn_tools.clear();
                    self.turn_tools_turn = Some(turn_id.clone());
                }
                self.turn_tools.insert(
                    tool.id.clone(),
                    TrackedTool {
                        tool: tool.clone(),
                        steps: None,
                    },
                );
            }
            ChatItem::Notice(notice) => {
                if let Some(count) = notice.sub_agents_stopped {
                    self.sub_agents_stopped = Some((notice.position, count));
                }
            }
            ChatItem::Session(_) => {}
        }
    }

    /// How many sub-agents the person stopped, while that is the Chat's last event: no
    /// turn has started since.
    pub fn stopped_sub_agents(&self) -> Option<i64> {
        let (position, count) = self.sub_agents_stopped?;
        self.last_turn
            .as_ref()
            .is_none_or(|turn| turn.position < position)
            .then_some(count)
    }

    /// What the latest turn did to ticketd's records, the first sentence of the records
    /// row the person sees last: the net (`attention::net_changes`) of the latest
    /// segment that changed anything, in order.
    pub fn first_change(&self) -> Option<ChatAgentChange> {
        let calls = self.turn_changes.get(self.changes_turn.as_ref()?)?;
        let segment_of = |tool_id: &str| {
            calls
                .iter()
                .find(|call| call.tool_id == tool_id)
                .map_or(0, |call| call.segment)
        };
        let latest = self.changes.iter().map(|(id, _)| segment_of(id)).max()?;
        let all: Vec<ChatAgentChange> = self
            .changes
            .iter()
            .filter(|(id, _)| segment_of(id) == latest)
            .flat_map(|(_, changes)| changes.iter().cloned())
            .collect();
        attention::net_changes(&all).into_iter().next()
    }

    /// What the segment of a turn `tool` ran in did to ticketd's records, netted by the
    /// Chat host's rule: what that segment's records row says. A steer starts a new
    /// segment, so the changes before it are not netted in again. `tool` counts
    /// whether or not it was noted yet.
    fn turn_net(&self, tool: &ChatTool, changes: &[ChatAgentChange]) -> Vec<ChatAgentChange> {
        let calls = tool
            .turn_id
            .as_ref()
            .and_then(|turn_id| self.turn_changes.get(turn_id));
        let noted = calls.and_then(|calls| calls.iter().find(|call| call.tool_id == tool.id));
        let segment = noted.map_or_else(
            || {
                tool.turn_id
                    .as_ref()
                    .and_then(|turn_id| self.steers.get(turn_id))
                    .copied()
                    .unwrap_or(0)
            },
            |call| call.segment,
        );
        let mut all: Vec<ChatAgentChange> = calls
            .into_iter()
            .flatten()
            .filter(|call| call.segment == segment)
            .flat_map(|call| {
                if call.tool_id == tool.id {
                    changes
                } else {
                    &call.changes
                }
                .iter()
                .cloned()
            })
            .collect();
        if noted.is_none() {
            all.extend(changes.iter().cloned());
        }
        attention::net_changes(&all)
    }

    /// How many files the latest turn changed, from the host's record of them.
    fn files_changed(&self) -> Option<usize> {
        let latest = self.last_turn.as_ref()?;
        self.reports
            .values()
            .filter(|tool| tool.turn_id.as_ref() == Some(&latest.id))
            .find_map(|tool| {
                ticketd_chat_host::records::read::<ticketd_chat_host::records::FilesRecord>(
                    &tool.name,
                    ticketd_chat_host::records::FILES_RECORD_NAME,
                    &tool.input,
                )
            })
            .map(|record| record.files.len())
    }

    /// The newest time any record of the Chat carries: a working row's time counts
    /// from here, so a long turn does not read as the day it started.
    fn touch(&mut self, at: Option<&str>) {
        if let Some(at) = at
            && self.updated_at.as_deref().is_none_or(|newest| at > newest)
        {
            self.updated_at = Some(at.to_owned());
        }
    }

    #[cfg(test)]
    fn updated_at(&self) -> Option<&str> {
        self.updated_at.as_deref()
    }

    /// Note the record and forward the same response text the tracker will project later.
    pub fn note_for_feed(&mut self, item: &mut ChatItem) {
        self.note(item);
        if let ChatItem::Message(message) = item
            && !message.complete
            && let Some(kept) = self.open.get(&message.id)
            && message.text != kept.text
        {
            message.text.clone_from(&kept.text);
        }
    }

    /// Keep the text the view has seen so a live state change can project it again.
    /// Returns whether the view has not been shown this message before.
    pub fn stream_text(&mut self, message_id: &str, turn_id: &str, delta: &str) -> bool {
        if let Some(message) = self.open.get_mut(message_id) {
            message.text.push_str(delta);
            return false;
        }
        let message = ChatMessage {
            id: message_id.to_owned(),
            position: 0,
            role: ChatRole::Assistant,
            text: delta.to_owned(),
            attachments: Vec::new(),
            complete: false,
            turn_id: Some(turn_id.to_owned()),
            native_sub_agent_run_id: None,
            owner: ChatOwner::Main,
            queued: false,
            held: false,
            editing: false,
            requires_link_context: false,
            handover: None,
            note: None,
            attempts: Vec::new(),
            created_at: String::new(),
        };
        self.open.insert(message_id.to_owned(), message);
        true
    }

    /// The last turn, when it failed with a kind of problem the person can act on.
    pub fn failed_turn(&self) -> Option<&ChatTurn> {
        self.last_turn.as_ref().filter(|turn| {
            matches!(
                TurnEnding::of(turn),
                Some(TurnEnding::Failed { kind, .. }) if kind != ProblemKind::Other
            )
        })
    }

    /// The latest interrupted Turn eligible for recovery.
    pub fn interrupted_turn(&self) -> Option<(&ChatTurn, &'static str)> {
        let turn = self.last_turn.as_ref()?;
        let title = match TurnEnding::of(turn).filter(TurnEnding::can_continue)? {
            TurnEnding::ContactLost(_) => "Turn interrupted",
            TurnEnding::StoppedByTicketd(reason) => reason.words(),
            TurnEnding::Completed | TurnEnding::Failed { .. } | TurnEnding::StoppedByPerson => {
                return None;
            }
        };
        Some((turn, title))
    }

    /// What the person decided about the approval asked for each tool call.
    pub fn decided(&self) -> &Decided {
        &self.decided
    }

    /// Whether an approval or a question asked from this tool call still waits for
    /// the person: the dock's card says it, so the call has no running row.
    pub fn awaits(&self, tool_id: &str) -> bool {
        self.pending
            .values()
            .any(|request| request.tool_id.as_deref() == Some(tool_id))
    }

    /// A tool call of the latest turn, or a sub-agent's, by its id.
    fn tool(&self, id: &str) -> Option<&ChatTool> {
        self.turn_tools
            .get(id)
            .or_else(|| self.sub_agent_tools.get(id))
            .map(|kept| &kept.tool)
    }

    /// Whether a finished `SubAgentRun` record update changes how any sub-agent Step reads.
    pub(crate) fn sub_agent_run_affects_steps(&self, run: &ChatSubAgentRun) -> bool {
        self.sub_agents
            .iter()
            .find(|record| record.native_id == run.sub_agent)
            .and_then(|record| record.runs.iter().find(|kept| kept.id == run.id))
            .is_none_or(|kept| {
                kept.state != run.state
                    || kept.position != run.position
                    || kept.terminal_only != run.terminal_only
            })
    }

    /// Keep the Harness reader's result once the full output can be read from history.
    /// The feed can project an earlier revision after noting a newer one in the same batch.
    pub(crate) fn release_saved_output(&mut self, record: &ChatItem, shown: &[Item]) {
        if let (ChatItem::Tool(tool), [Item::Steps { steps, .. }]) = (record, shown)
            && matches!(
                tool.state,
                ChatToolState::Completed | ChatToolState::Failed | ChatToolState::Declined
            )
            && steps.iter().any(|step| step.full_output.is_some())
            && let Some(kept) = self
                .turn_tools
                .get_mut(&tool.id)
                .or_else(|| self.sub_agent_tools.get_mut(&tool.id))
            && kept.tool.output.is_some()
            && kept.tool == *tool
        {
            kept.steps = Some(steps.clone());
            kept.tool.output = None;
        }
    }

    /// Drops what a row never says: the output of Steps and background tasks, and the input of
    /// a finished Step no request waits on. A workspace keeps one of these for every Chat.
    pub(crate) fn release_for_row(&mut self) {
        let asked: HashSet<&str> = self
            .pending
            .values()
            .filter_map(|request| request.tool_id.as_deref())
            .collect();
        let turn = self.turn_tools.values_mut().map(|kept| &mut kept.tool);
        let sub = self.sub_agent_tools.values_mut().map(|kept| &mut kept.tool);
        for tool in turn.chain(sub) {
            if tool.state != ChatToolState::Running {
                tool.output = None;
                if !asked.contains(tool.id.as_str()) {
                    tool.input = String::new();
                }
            }
        }
        for task in &mut self.background_tasks {
            task.output_preview = String::new();
        }
    }

    #[cfg(test)]
    pub(crate) fn retained_output_capacity(&self) -> (usize, usize) {
        let full: usize = self
            .turn_tools
            .values()
            .chain(self.sub_agent_tools.values())
            .filter_map(|kept| kept.tool.output.as_ref())
            .map(String::capacity)
            .chain(
                self.older_sub_agent_tools_by_owner
                    .values()
                    .flatten()
                    .filter_map(|tool| tool.output.as_ref())
                    .map(String::capacity),
            )
            .sum();
        let previews = self
            .turn_tools
            .values()
            .chain(self.sub_agent_tools.values())
            .filter_map(|kept| kept.steps.as_ref())
            .flatten()
            .filter_map(|step| step.output.as_ref())
            .map(String::capacity)
            .sum();
        (full, previews)
    }

    fn tool_steps(&self, tool: &ChatTool, chat: &Chat) -> Vec<Step> {
        let harness = self.harness_at(tool.turn_id.as_deref(), tool.position, chat);
        self.turn_tools
            .get(&tool.id)
            .or_else(|| self.sub_agent_tools.get(&tool.id))
            .and_then(|kept| kept.steps.as_ref().filter(|_| kept.tool == *tool))
            .cloned()
            .unwrap_or_else(|| steps(tool, harness, chat, home_folder().as_deref()))
    }

    /// Tool calls to show again because an approval asked for them was decided since
    /// the last call. Calls of an earlier turn are not kept and read right on a resync.
    pub fn refolded(&mut self) -> Vec<ChatItem> {
        std::mem::take(&mut self.refold)
            .iter()
            .filter_map(|id| self.tool(id).cloned().map(ChatItem::Tool))
            .collect()
    }

    /// Records whose display depends on the turn or on live state, to show again after
    /// either changed.
    pub fn dependents(&self) -> Vec<ChatItem> {
        let open = self.open.values().cloned().map(ChatItem::Message);
        let pending = self.pending.values().cloned().map(ChatItem::Interaction);
        let reports = self.reports.values().cloned().map(ChatItem::Tool);
        open.chain(pending).chain(reports).collect()
    }
}

fn approval_option(decision: ApprovalDecision) -> RequestOption {
    let (id, label, scope) = match decision {
        ApprovalDecision::Allow => ("allow", "Allow once", ApprovalScope::AllowOnce),
        ApprovalDecision::AllowForSession => (
            "allow_for_session",
            "Allow for this session",
            ApprovalScope::AllowForSession,
        ),
        ApprovalDecision::Deny => ("deny", "Deny", ApprovalScope::DenyOnce),
    };
    RequestOption {
        id: id.to_owned(),
        label: label.to_owned(),
        description: None,
        warning: None,
        approval_scope: Some(scope),
    }
}

/// A question's choice: its words are its id.
fn written_option(option: &QuestionOption) -> RequestOption {
    RequestOption {
        id: option.label.clone(),
        label: option.label.clone(),
        description: option.description.clone(),
        warning: None,
        approval_scope: None,
    }
}

/// The decision an approval option id stands for.
pub fn approval_decision(option_id: &str) -> Option<ApprovalDecision> {
    [
        ApprovalDecision::Allow,
        ApprovalDecision::AllowForSession,
        ApprovalDecision::Deny,
    ]
    .into_iter()
    .find(|decision| approval_option(*decision).id == option_id)
}

/// What the person decided about the tool calls approvals were asked for, by tool id.
pub type Decided = HashMap<String, String>;

/// An answered approval's decision as its step's tooltip says it.
fn approval_outcome(interaction: &ChatInteraction) -> Option<String> {
    if !matches!(
        interaction.kind,
        ChatInteractionKind::Approval | ChatInteractionKind::ConnectorApproval
    ) || interaction.state != ChatInteractionState::Answered
    {
        return None;
    }
    Some(
        match interaction.response.as_deref()? {
            "allow" => "You allowed this once",
            "always_allow" => "You chose Always allow",
            "allow for session" => "You allowed this for this session",
            "deny" => "You declined this",
            choice if let Some(label) = choice.strip_prefix("choice:") => {
                return Some(format!("You chose {label}"));
            }
            _ => "You answered this",
        }
        .to_owned(),
    )
}

/// What an approval asks to do, from the step it was asked for: the title's verb, and
/// what follows it inline (the command, or the files).
fn asked_to(steps: &[Step]) -> Option<(&'static str, &'static str, String)> {
    if let [step] = steps {
        return asked_to_step(step);
    }
    let subjects = steps
        .iter()
        .filter_map(asked_to_step)
        .map(|(_, asked, subject)| {
            let action = asked.strip_prefix("asked to ").unwrap_or("");
            [action, subject.as_str()]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>();
    (!subjects.is_empty()).then(|| ("wants to", "asked to", subjects.join(", ")))
}

fn asked_to_step(step: &Step) -> Option<(&'static str, &'static str, String)> {
    if step.ticketd.is_some() {
        // The view says the sentences after "wants to"; the subject keeps the command.
        return Some(("wants to", "asked to", step.target.clone()));
    }
    if step.variant == Some("plan") {
        return Some((
            "wants to write its plan",
            "asked to write its plan",
            String::new(),
        ));
    }
    let targets = || {
        let included = step
            .targets
            .iter()
            .map(|target| target.text.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        match &step.omitted_files {
            Some(omitted) => {
                let summary = match omitted.count {
                    Some(count) => {
                        let files = step.targets.len() as u64 + u64::from(count);
                        let file_word = if files == 1 { "file" } else { "files" };
                        let paths = if count == 1 { "path" } else { "paths" };
                        format!("{files} {file_word} ({count} {paths} omitted)")
                    }
                    None => "files (partial list)".to_owned(),
                };
                if included.is_empty() {
                    summary
                } else {
                    format!("{summary} including {included}")
                }
            }
            None => included,
        }
    };
    match step.kind {
        "read" if step.variant == Some("list") => {
            Some(("wants to list", "asked to list", targets()))
        }
        "read" => Some(("wants to read", "asked to read", targets())),
        "search" => Some(("wants to search for", "asked to search for", targets())),
        "run" => Some(("wants to run", "asked to run", step.target.clone())),
        "create" if step.omitted_files.is_some() => {
            Some(("wants to create", "asked to create", targets()))
        }
        "edit" | "create" => Some(("wants to edit", "asked to edit", targets())),
        "delete" => Some(("wants to delete", "asked to delete", targets())),
        "web" if step.variant == Some("fetch") => {
            Some(("wants to open", "asked to open", targets()))
        }
        "web" => Some((
            "wants to search the web for",
            "asked to search the web for",
            targets(),
        )),
        _ => None,
    }
}

/// A stored request as the dock or a receipt shows it. `step` is the step an approval
/// was asked for, when the harness named it: its title then says what it would do,
/// worded so the subject follows inline ("Claude Code wants to run `npm install`").
fn request(interaction: &ChatInteraction, live: &ChatLive, harness: &str, steps: &[Step]) -> Item {
    let asked = live
        .interactions
        .iter()
        .find(|request| request.interaction_id == interaction.id)
        .filter(|_| interaction.state == ChatInteractionState::Pending);
    let connector = ticketd_core::connector_calls::ConnectorApproval::stored(interaction);
    let approval = matches!(
        interaction.kind,
        ChatInteractionKind::Approval | ChatInteractionKind::ConnectorApproval
    );
    let state = match (interaction.state, asked) {
        (ChatInteractionState::Answered, _) => "answered",
        (ChatInteractionState::Pending, Some(_)) => "pending",
        // A stored request with no live one behind it can no longer be answered.
        (ChatInteractionState::Pending | ChatInteractionState::Expired, _) => "expired",
    };
    let pending = state == "pending";
    let prompt = Some(interaction.prompt.clone()).filter(|prompt| !prompt.is_empty());
    let step = steps.first();
    let plan = steps.len() == 1 && step.is_some_and(|step| step.variant == Some("plan"));
    // A sub-agent's request is worded without its asker's name: the interface writes the
    // sub-agent's title (a link to its view) where the harness's name would stand.
    let owner = match &interaction.owner {
        ChatOwner::SubAgent { native_id } => Some(native_id.clone()),
        ChatOwner::Main => None,
    };
    let by = |words: &str| match &owner {
        Some(_) => words.to_owned(),
        None => format!("{harness} {words}"),
    };
    let (title, subject) = match (approval, asked_to(steps)) {
        // Its plan's path is the harness's own; the title says what it is.
        (true, Some((wants, asked, _))) if plan => (by(if pending { wants } else { asked }), None),
        (true, Some((wants, asked, what))) => (
            by(if pending { wants } else { asked }),
            Some(what).filter(|what| !what.is_empty()).or(prompt),
        ),
        (true, None) if prompt.is_some() => (
            by(if pending {
                "wants approval for"
            } else {
                "asked for approval for"
            }),
            prompt,
        ),
        (true, None) if pending => (by("is asking for approval"), None),
        (true, None) => (by("asked for approval"), None),
        (false, _) if pending => (by("is asking you"), prompt),
        (false, _) => (by("asked you"), prompt),
    };
    let (title, subject) = connector.as_ref().map_or((title, subject), |approval| {
        let verb = if pending { "wants to" } else { "asked to" };
        (
            format!(
                "{} {verb} {} in {}",
                approval.asker, approval.action, approval.service
            ),
            None,
        )
    });
    let (mut options, free_text) = match asked.map(|request| &request.kind) {
        Some(InteractionKind::Approval { decisions, .. }) => (
            decisions.iter().copied().map(approval_option).collect(),
            false,
        ),
        Some(InteractionKind::NativeApproval { options, .. }) => (
            options
                .iter()
                .map(|option| RequestOption {
                    id: option.id.clone(),
                    label: option.label.clone(),
                    description: None,
                    warning: option.warning.clone(),
                    approval_scope: option.kind.map(ApprovalScope::from),
                })
                .collect(),
            false,
        ),
        Some(InteractionKind::Question { questions }) => match questions.as_slice() {
            [question] if question.options.is_empty() => (Vec::new(), true),
            // Both harnesses take written words where they offer choices.
            [question] if !question.multi_select => {
                (question.options.iter().map(written_option).collect(), true)
            }
            _ => (Vec::new(), false),
        },
        None => (Vec::new(), false),
    };
    if connector.is_some()
        && let Some(decline) = options.iter_mut().find(|option| option.id == "deny")
    {
        decline.label = "Decline".into();
    }
    let parts = match asked.map(|request| &request.kind) {
        Some(InteractionKind::Question { questions }) => match questions.as_slice() {
            [] => None,
            [question] if question.options.is_empty() || !question.multi_select => None,
            _ => Some(
                questions
                    .iter()
                    .map(|question| RequestPart {
                        id: question.id.clone(),
                        prompt: question.prompt.clone(),
                        options: question.options.iter().map(written_option).collect(),
                        multi_select: question.multi_select,
                    })
                    .collect(),
            ),
        },
        _ => None,
    };
    let response = interaction
        .response
        .as_deref()
        .filter(|_| state == "answered");
    let outcome = approval_outcome(interaction).or_else(|| {
        response
            .filter(|_| !approval)
            .map(|answer| format!("You answered: {answer}"))
    });
    Item::Request {
        id: interaction.id.clone(),
        turn_id: interaction.turn_id.clone(),
        owner,
        request: if approval { "approval" } else { "question" },
        title,
        reason: match &connector {
            Some(approval) => approval.prior_uncertain.then(|| {
                "An earlier change here was not confirmed. Check the current content before allowing another change.".into()
            }),
            None => interaction.reason.clone().filter(|reason| !reason.is_empty()),
        },
        connector_approval: connector.map(|approval| Box::new(approval.into())),
        proposed_edits: match asked.map(|request| &request.kind) {
            Some(
                InteractionKind::Approval { proposed_edits, .. }
                | InteractionKind::NativeApproval { proposed_edits, .. },
            ) if pending => proposed_edits.clone(),
            _ => None,
        },
        options,
        free_text,
        parts,
        state,
        outcome,
        answer: response.filter(|_| !approval).map(str::to_owned),
        folded: interaction.kind == ChatInteractionKind::Approval && state == "answered",
        at: interaction.asked_at.clone().unwrap_or_default(),
        resolved_at: interaction.resolved_at.clone(),
        command: step
            .filter(|_| approval)
            .and_then(|step| step.command.clone())
            .filter(|command| Some(command) != subject.as_ref()),
        folder: step
            .filter(|_| approval)
            .and_then(|step| step.folder.clone()),
        ticketd: step
            .filter(|_| approval)
            .and_then(|step| step.ticketd.clone()),
        subject,
    }
}

/// The changes kept by the host's record of what the agent changed, if `tool` is one.
fn agent_changes(tool: &ChatTool) -> Option<Vec<ChatAgentChange>> {
    (tool.name == AGENT_CHANGES_RECORD_NAME)
        .then(|| serde_json::from_str(&tool.input).ok())
        .flatten()
}

/// A path as a step row shows it: relative to the Chat's folder, and with `~` for the
/// home folder outside it.
fn shown_path(path: &str, folder: &str, home: Option<&str>) -> String {
    let within = |base: &str| {
        let base = base.trim_end_matches(['/', '\\']);
        let rest = path.strip_prefix(base)?;
        if rest.is_empty() {
            return Some("");
        }
        rest.strip_prefix(['/', '\\'])
    };
    if !folder.is_empty()
        && let Some(rest) = within(folder)
    {
        return if rest.is_empty() {
            ".".to_owned()
        } else {
            rest.to_owned()
        };
    }
    match home.filter(|home| !home.is_empty()).and_then(within) {
        Some("") => "~".to_owned(),
        Some(rest) => format!("~/{rest}"),
        None => path.to_owned(),
    }
}

fn target(text: &str) -> StepTarget {
    StepTarget {
        text: text.to_owned(),
        lines: None,
        scope: None,
    }
}

/// A web page as `host/path`.
fn page(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    rest.trim_end_matches('/').to_owned()
}

fn word_tool_step(
    action: ToolStep,
    base: &Step,
    folder: &str,
    home: Option<&str>,
    raw_output: Option<&str>,
) -> Step {
    let mut step = base.clone();
    step.omitted_files = action.omitted_files.map(|omitted| OmittedFilesView {
        count: match omitted {
            OmittedFiles::Count(count) => Some(count.get()),
            OmittedFiles::Unknown => None,
        },
    });
    let path = |text: &str| shown_path(text, folder, home);
    let paths = |paths: Vec<String>| paths.into_iter().map(|file| target(&path(&file))).collect();
    let create = matches!(action.action, StepAction::Create { .. });
    step.targets = match action.action {
        StepAction::Read(ReadAction::Files(files)) => {
            step.kind = "read";
            files
                .into_iter()
                .map(|file| StepTarget {
                    text: path(&file.path),
                    lines: file.lines.map(|(first, last)| [first, last]),
                    scope: None,
                })
                .collect()
        }
        StepAction::Read(ReadAction::List(files)) => {
            step.kind = "read";
            step.variant = Some("list");
            paths(files)
        }
        StepAction::Search {
            targets,
            no_matches,
        } => {
            step.kind = "search";
            step.no_matches = no_matches;
            targets
                .into_iter()
                .map(|search| StepTarget {
                    text: search.query,
                    lines: None,
                    scope: search.scope.map(|scope| match scope {
                        SearchScope::Path(scope) => path(&scope),
                        SearchScope::Pattern(scope) => scope,
                    }),
                })
                .collect()
        }
        StepAction::Edit { targets, counts } | StepAction::Create { targets, counts } => {
            step.kind = if create { "create" } else { "edit" };
            step.added_lines = counts.added;
            step.removed_lines = counts.removed;
            match targets {
                FileTargets::Paths(files) => paths(files),
                FileTargets::Plan { .. } => {
                    step.variant = Some("plan");
                    Vec::new()
                }
            }
        }
        StepAction::Delete {
            paths: files,
            counts,
        } => {
            step.kind = "delete";
            step.added_lines = counts.added;
            step.removed_lines = counts.removed;
            paths(files)
        }
        StepAction::Run(run) => {
            step.kind = "run";
            match run {
                RunAction::Command => Vec::new(),
                RunAction::CommandUnavailable {
                    working_directory,
                    exit_code,
                } => {
                    step.folder = working_directory
                        .map(|folder| path(&folder))
                        .filter(|folder| folder != ".");
                    step.exit_code = exit_code;
                    Vec::new()
                }
                RunAction::Script { interpreters } => {
                    step.variant = Some("script");
                    interpreters.iter().map(|program| target(program)).collect()
                }
            }
        }
        StepAction::Web(web) => {
            step.kind = "web";
            match web {
                WebAction::Search { query } => vec![target(&query)],
                WebAction::Fetch { url } => {
                    step.variant = Some("fetch");
                    vec![target(&page(&url))]
                }
            }
        }
        StepAction::Other { name } => {
            let targets = vec![target(&name)];
            step.target = name;
            targets
        }
    };
    if let Some(command) = action.command {
        step.target = match &command.ticketd_calls {
            Some(calls) => calls
                .iter()
                .map(|args| step_kind::ticketd_command(args))
                .collect::<Vec<_>>()
                .join("; "),
            None => step_kind::shown_command(&command.display),
        };
        step.ticketd = command
            .ticketd_calls
            .as_deref()
            .and_then(|calls| chat_ticketd::sentences_with_output(calls, raw_output));
        step.command = Some(command.display);
        step.description = action.description;
        step.folder = command
            .working_directory
            .map(|folder| path(&folder))
            .filter(|folder| folder != ".");
        step.exit_code = command.exit_code;
        step.duration_ms = command.duration_ms;
        step.timed_out = command.timed_out;
    }
    if let Some(outcome) = action.outcome {
        step.state = match outcome {
            StepOutcomeOverride::Completed => "done",
            StepOutcomeOverride::Declined => "declined",
        };
    }
    step
}

/// Word each action the harness reader found in the tool evidence. A call still running
/// reads as running while the turn it ran in is the Chat's active turn.
fn steps(tool: &ChatTool, harness: &str, chat: &Chat, home: Option<&str>) -> Vec<Step> {
    let running = tool.turn_id.is_some()
        && chat.active_turn.as_ref().map(|turn| &turn.id) == tool.turn_id.as_ref();
    steps_while(tool, harness, chat, home, running)
}

/// As `steps`, when the caller knows whether the work the call belongs to still goes on:
/// the active turn for the main agent's, the run for a sub-agent's.
fn steps_while(
    tool: &ChatTool,
    harness: &str,
    chat: &Chat,
    home: Option<&str>,
    active: bool,
) -> Vec<Step> {
    let cut = tool
        .output_truncated
        .then_some("earlier output cut, ticketd keeps the last 1 MiB".to_owned());
    let base = Step {
        kind: "other",
        variant: None,
        target: tool.name.clone(),
        targets: vec![target(&tool.name)],
        omitted_files: None,
        pictures: [
            ticketd_core::harnesses::CLAUDE_CODE.key.as_str(),
            ticketd_core::harnesses::CODEX.key.as_str(),
        ]
        .contains(&chat.harness.as_str())
        .then(|| ticketd_chat_host::read_step_pictures(&tool.input))
        .filter(|pictures| !pictures.is_empty()),
        command: None,
        description: None,
        exit_code: None,
        folder: None,
        timed_out: false,
        duration_ms: None,
        no_matches: false,
        state: "done",
        result: cut,
        output: tool.output.as_deref().map(output_tail).map(str::to_owned),
        full_output: tool
            .output
            .as_ref()
            .filter(|output| output_tail(output).len() < output.len())
            .map(|output| FullOutput {
                tool_id: tool.id.clone(),
                bytes: output.len(),
            }),
        started_at: tool.started_at.clone(),
        added_lines: None,
        removed_lines: None,
        decision: None,
        ticketd: None,
        awaiting: false,
    };
    if tool.name == CONTEXT_RECORD_NAME {
        let output = [
            (!tool.input.is_empty()).then_some(tool.input.as_str()),
            tool.output.as_deref(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n\n");
        return vec![Step {
            target: format!("ticketd gave {} this Chat's context", harness_name(harness)),
            targets: Vec::new(),
            result: None,
            output: Some(output),
            full_output: None,
            ..base
        }];
    }
    let state = match tool.state {
        ChatToolState::Running if active => "running",
        ChatToolState::Running => "not_finished",
        ChatToolState::Completed => "done",
        ChatToolState::Failed => "failed",
        ChatToolState::Declined => "declined",
        ChatToolState::Unknown => "unknown",
    };
    let base = Step { state, ..base };
    let connector_change = tool.name == ticketd_core::connector_calls::CHANGE_STEP_RECORD;
    if (connector_change || tool.name == ticketd_core::connector_calls::STEP_RECORD)
        && tool.id.starts_with("ticketd:connector:")
        && let Ok(record) =
            serde_json::from_str::<ticketd_core::connector_calls::CallStep>(&tool.input)
    {
        return vec![Step {
            kind: "run",
            state: if record.blocked {
                "blocked"
            } else {
                base.state
            },
            target: record.target.clone(),
            targets: Vec::new(),
            result: record.why.clone(),
            ticketd: Some(vec![chat_ticketd::connector_call(record, connector_change)]),
            ..base
        }];
    }
    if let Some(words) = tool_words::tool_words(tool, harness, state) {
        let output = words.answer.as_deref().map(output_tail).map(str::to_owned);
        return vec![Step {
            target: words.name,
            description: Some(words.label),
            output,
            ..base
        }];
    }
    let folder = chat.execution_folder.as_str();
    read_tool_steps(
        harness,
        ToolEvidence {
            name: &tool.name,
            input: &tool.input,
            output: tool.output.as_deref(),
            state: tool.state,
            working_directory: folder,
        },
    )
    .into_iter()
    .map(|action| word_tool_step(action, &base, folder, home, tool.output.as_deref()))
    .collect()
}

/// One history record as a transcript item, or `None` when it has no row of its own.
pub fn item(
    record: &ChatItem,
    chat: &Chat,
    live: &ChatLive,
    fresh: Option<FreshHistory>,
    tracker: &Tracker,
) -> Option<Item> {
    Some(match record {
        ChatItem::Session(session) => {
            // A session recorded before it kept its Harness is the Chat's.
            let harness_id = if session.harness.is_empty() {
                &chat.harness
            } else {
                &session.harness
            };
            let harness = harness_name(harness_id);
            if session.origin != ChatSessionOrigin::FreshSession {
                return None;
            }
            let history = fresh
                .filter(|fresh| session.position > fresh.after)
                .map(|fresh| (fresh.history, fresh.count))
                .or_else(|| {
                    (history_recovery(harness_id) == Some(HistoryRecovery::StartFresh))
                        .then_some(("none", 0))
                });
            match history {
                Some((history, count)) => Item::Session {
                    id: session.id.clone(),
                    at: session.started_at.clone(),
                    history,
                    count,
                },
                None => Item::Marker {
                    id: session.id.clone(),
                    at: session.started_at.clone(),
                    reason: "note",
                    message: Some(format!("Continued in a fresh {harness} session.")),
                    turn_id: None,
                    owner: None,
                    count: None,
                    usage_limit: None,
                },
            }
        }
        ChatItem::Message(message) if message.editing && message.queued => return None,
        ChatItem::Message(message) if message.role == ChatRole::User => {
            let (owner, turn_id, delivery) = match &message.owner {
                ChatOwner::Main => (
                    None,
                    message
                        .attempts
                        .iter()
                        .rev()
                        .find_map(|attempt| attempt.turn_id.clone())
                        .or(message.turn_id.clone()),
                    delivery(message, live)?,
                ),
                ChatOwner::SubAgent { native_id } => {
                    // Refused messages stay with the compose draft. Only native evidence
                    // makes a message part of this transcript.
                    let accepted = message.native_sub_agent_run_id.as_ref()?;
                    let run = tracker
                        .sub_agent(native_id)?
                        .runs
                        .iter()
                        .find(|run| run.native_run_id.as_ref() == Some(accepted));
                    // Older Workspaces may have acknowledged a run without recording
                    // its outcome. Keep that input visible under its native run ID.
                    let turn_id = run.map_or_else(
                        || format!("{native_id}:native-run:{accepted}"),
                        |run| run_id(native_id, Some(run)),
                    );
                    (Some(native_id.clone()), Some(turn_id), "delivered")
                }
            };
            Item::User {
                id: message.id.clone(),
                at: message.created_at.clone(),
                text: message.text.clone(),
                attachments: message.attachments.clone(),
                delivery,
                turn_id,
                owner,
                steer: message
                    .attempts
                    .last()
                    .is_some_and(|attempt| attempt.intent == ChatSubmissionIntent::Steer),
                note: message.note.clone(),
                handoff: handover_view::unconfirmed(message),
            }
        }
        // A sub-agent's message is one of its run's, and complete when it was said.
        ChatItem::Message(message) if let ChatOwner::SubAgent { native_id } = &message.owner => {
            Item::Response {
                id: message.id.clone(),
                at: message.created_at.clone(),
                text: message.text.clone(),
                state: if message.complete {
                    "complete"
                } else {
                    "partial"
                },
                turn_id: Some(run_id(
                    native_id,
                    tracker.run_at(native_id, message.position),
                )),
                owner: Some(native_id.clone()),
            }
        }
        ChatItem::Message(message) => {
            let active = chat.active_turn.as_ref().map(|turn| &turn.id);
            Item::Response {
                id: message.id.clone(),
                at: message.created_at.clone(),
                text: message.text.clone(),
                state: if message.complete {
                    "complete"
                } else if active.is_some() && active == message.turn_id.as_ref() {
                    "streaming"
                } else {
                    "partial"
                },
                turn_id: message.turn_id.clone(),
                owner: None,
            }
        }
        ChatItem::Turn(turn) => {
            let ending = TurnEnding::of(turn)?;
            let usage_limit = matches!(
                ending,
                TurnEnding::Failed {
                    kind: ProblemKind::QuotaExhausted,
                    ..
                }
            )
            .then_some(true);
            let harness = harness_name(tracker.turn_harness(turn, chat));
            let (reason, message) = match ending {
                TurnEnding::Completed => return None,
                // ticketd stopped it, whether or not the harness reported the turn.
                TurnEnding::StoppedByTicketd(stop) => (stop.marker(), None),
                TurnEnding::StoppedByPerson => ("stopped", turn.detail.clone()),
                TurnEnding::Failed { message, .. } => (
                    "failed",
                    Some(message.unwrap_or("The turn failed.".to_owned())),
                ),
                TurnEnding::ContactLost(reason) => (
                    "note",
                    Some(format!(
                        "Contact with {harness} was lost ({}). Whether this turn finished is unknown.",
                        reason.as_deref().unwrap_or("no detail")
                    )),
                ),
            };
            Item::Marker {
                id: turn.id.clone(),
                at: turn.ended_at.clone().unwrap_or(turn.started_at.clone()),
                reason,
                message,
                turn_id: Some(turn.id.clone()),
                owner: None,
                count: None,
                usage_limit,
            }
        }
        // The call that started a sub-agent is told by the sub-agent's own row.
        ChatItem::Tool(tool) if tracker.starts_sub_agent(tool, chat) => return None,
        // A sub-agent's Step is one of its run's: its row reads as running while the run does.
        ChatItem::Tool(tool) if let ChatOwner::SubAgent { native_id } = &tool.owner => {
            let run = tracker.run_at(native_id, tool.position);
            let running = run.is_some_and(|run| run.state == ChatSubAgentState::Running);
            let this_run = run_id(native_id, run);
            // Its reasoning and files, and the records it changed, are its run's report.
            if let Some(report) =
                chat_reports::sub_agent_report(tool, this_run.clone(), running, chat, &|path| {
                    shown_path(path, &chat.execution_folder, home_folder().as_deref())
                })
            {
                return Some(report_item(tool, report, Some(native_id.clone())));
            }
            if let Some(changes) = agent_changes(tool) {
                let net = tracker.sub_agent_net(tool, &changes, native_id, run);
                return Some(Item::Records {
                    id: tool.id.clone(),
                    at: String::new(),
                    gone: vec![None; changes.len()],
                    net_gone: vec![None; net.len()],
                    net,
                    changes,
                    turn_id: Some(this_run),
                    owner: Some(native_id.clone()),
                });
            }
            Item::Steps {
                id: tool.id.clone(),
                at: String::new(),
                steps: steps_while(
                    tool,
                    tracker.harness_at(tool.turn_id.as_deref(), tool.position, chat),
                    chat,
                    home_folder().as_deref(),
                    running,
                )
                .into_iter()
                .map(|step| Step {
                    decision: tracker.decided().get(&tool.id).cloned(),
                    awaiting: tracker.awaits(&tool.id),
                    ..step
                })
                .collect(),
                turn_id: Some(run_id(native_id, run)),
                owner: Some(native_id.clone()),
            }
        }
        ChatItem::SubAgentRun(_) => return None,
        ChatItem::Tool(tool)
            if let Some(report) = chat_reports::report(tool, chat, live, &|path| {
                shown_path(path, &chat.execution_folder, home_folder().as_deref())
            }) =>
        {
            report_item(tool, report, None)
        }
        ChatItem::Tool(tool) if let Some(changes) = agent_changes(tool) => {
            let net = tracker.turn_net(tool, &changes);
            Item::Records {
                id: tool.id.clone(),
                at: String::new(),
                gone: vec![None; changes.len()],
                net_gone: vec![None; net.len()],
                net,
                changes,
                turn_id: tool.turn_id.clone(),
                owner: None,
            }
        }
        ChatItem::Tool(tool) => Item::Steps {
            id: tool.id.clone(),
            at: String::new(),
            steps: tracker
                .tool_steps(tool, chat)
                .into_iter()
                .map(|step| Step {
                    decision: tracker.decided().get(&tool.id).cloned(),
                    awaiting: tracker.awaits(&tool.id),
                    ..step
                })
                .collect(),
            turn_id: tool.turn_id.clone(),
            owner: None,
        },
        ChatItem::Interaction(interaction) => {
            let rows = interaction
                .tool_id
                .as_deref()
                .and_then(|id| tracker.tool(id))
                .map(|tool| tracker.tool_steps(tool, chat))
                .unwrap_or_default();
            let harness = harness_name(tracker.harness_at(
                interaction.turn_id.as_deref(),
                interaction.position,
                chat,
            ));
            // An accepted request can reach the view before the sub-agent record.
            let mut item = request(interaction, live, harness, &rows);
            if let (ChatOwner::SubAgent { native_id }, Item::Request { turn_id, .. }) =
                (&interaction.owner, &mut item)
            {
                let run = tracker.run_at(native_id, interaction.position);
                *turn_id = Some(run_id(native_id, run));
            }
            item
        }
        // The person stopped sub-agents while no turn ran: the row counts them.
        ChatItem::Notice(notice) if notice.sub_agents_stopped.is_some() => Item::Marker {
            id: notice.id.clone(),
            at: notice.created_at.clone(),
            reason: "sub_agents_stopped",
            message: None,
            turn_id: None,
            owner: None,
            count: notice.sub_agents_stopped,
            usage_limit: None,
        },
        ChatItem::Notice(notice) => Item::Marker {
            id: notice.id.clone(),
            at: notice.created_at.clone(),
            // What the harness said folds with its turn; ticketd's own notes stay.
            reason: if notice.from_harness {
                "warning"
            } else {
                "note"
            },
            message: Some(readable_notice(&notice.text)),
            turn_id: None,
            owner: None,
            count: None,
            usage_limit: None,
        },
    })
}

/// The host marks a refused explicit steer with a `refused_steer:` text prefix; it is a
/// marker for code, not words for the person.
fn readable_notice(text: &str) -> String {
    text.strip_prefix("refused_steer:")
        .map_or(text, str::trim_start)
        .to_owned()
}

fn report_item(tool: &ChatTool, report: Report, owner: Option<String>) -> Item {
    let (id, at) = (tool.id.clone(), String::new());
    match report {
        Report::Reasoning {
            turn_id,
            state,
            record,
        } => Item::Reasoning {
            id,
            at,
            turn_id,
            state,
            started_at: record.started_at,
            ended_at: record.ended_at,
            text: record.text,
            heading: record.heading,
            owner,
        },
        Report::Plan {
            turn_id,
            state,
            steps,
            explanation,
        } => Item::Plan {
            id,
            at,
            turn_id,
            state,
            steps,
            explanation,
        },
        Report::Files {
            turn_id,
            state,
            files,
        } => Item::Files {
            id,
            at,
            turn_id,
            state,
            files,
            owner,
        },
    }
}

/// When a turn started and ended, and how; the view folds the turn under one row
/// that says this.
fn turn_item(turn: &ChatTurn, harness: &str) -> Item {
    Item::Turn {
        harness: Some(HandoverParty::named(None, harness).harness),
        model: turn.model.clone(),
        id: format!("turn:{}", turn.id),
        at: turn.started_at.clone(),
        turn_id: turn.id.clone(),
        started_at: turn.started_at.clone(),
        ended_at: turn.ended_at.clone(),
        outcome: match TurnEnding::of(turn) {
            None => "active",
            Some(TurnEnding::Completed) => "completed",
            Some(TurnEnding::StoppedByPerson) => "stopped",
            Some(TurnEnding::Failed { .. }) => "failed",
            Some(TurnEnding::StoppedByTicketd(_)) => "quit",
            Some(TurnEnding::ContactLost(_)) => "lost",
        },
        owner: None,
        origin: turn.origin.as_ref().map(|origin| TurnOriginView {
            by: match origin.by {
                ChatTurnStarter::Harness => "harness",
                ChatTurnStarter::Ticketd => "ticketd",
                ChatTurnStarter::TicketdContinue => "ticketd_continue",
            },
            sub_agent: origin.sub_agent.clone(),
        }),
    }
}

/// Whether a saved finished tool record's raw output can be dropped once its preview and
/// `full_output` metadata have been projected.
pub(crate) fn can_release_record_output(record: &ChatItem, shown: &[Item]) -> bool {
    let (ChatItem::Tool(tool), [Item::Steps { steps, .. }]) = (record, shown) else {
        return false;
    };
    matches!(
        tool.state,
        ChatToolState::Completed | ChatToolState::Failed | ChatToolState::Declined
    ) && tool.output.is_some()
        && tool.name != CONTEXT_RECORD_NAME
        && !chat_reports::is_report(tool)
        && tool.name != AGENT_CHANGES_RECORD_NAME
        && steps.iter().any(|step| step.full_output.is_some())
}

fn background_task_changed(prev: &BackgroundTaskView, next: &BackgroundTaskView) -> bool {
    let BackgroundTaskView {
        id: p_id,
        native_id: p_native_id,
        kind: p_kind,
        state: p_state,
        owner: p_owner,
        tool_id: p_tool_id,
        title: p_title,
        command: p_command,
        summary: p_summary,
        stopped_by: p_stopped_by,
        stop_reason: p_stop_reason,
        started_at: p_started_at,
        ended_at: p_ended_at,
        elapsed_ms: p_elapsed_ms,
        stoppable: p_stoppable,
        output_available: p_output_available,
        output_source: p_output_source,
        output_file: p_output_file,
        exit_code: p_exit_code,
        harness_name: p_harness_name,
    } = prev;
    let BackgroundTaskView {
        id: n_id,
        native_id: n_native_id,
        kind: n_kind,
        state: n_state,
        owner: n_owner,
        tool_id: n_tool_id,
        title: n_title,
        command: n_command,
        summary: n_summary,
        stopped_by: n_stopped_by,
        stop_reason: n_stop_reason,
        started_at: n_started_at,
        ended_at: n_ended_at,
        elapsed_ms: n_elapsed_ms,
        stoppable: n_stoppable,
        output_available: n_output_available,
        output_source: n_output_source,
        output_file: n_output_file,
        exit_code: n_exit_code,
        harness_name: n_harness_name,
    } = next;
    let elapsed_changed = if *p_state == "running" && *n_state == "running" {
        false
    } else {
        p_elapsed_ms != n_elapsed_ms
    };
    p_id != n_id
        || p_native_id != n_native_id
        || p_kind != n_kind
        || p_state != n_state
        || p_owner != n_owner
        || p_tool_id != n_tool_id
        || p_title != n_title
        || p_command != n_command
        || p_summary != n_summary
        || p_stopped_by != n_stopped_by
        || p_stop_reason != n_stop_reason
        || p_started_at != n_started_at
        || p_ended_at != n_ended_at
        || elapsed_changed
        || p_stoppable != n_stoppable
        || p_output_available != n_output_available
        || p_output_source != n_output_source
        || p_output_file != n_output_file
        || p_exit_code != n_exit_code
        || p_harness_name != n_harness_name
}

/// Whether two `ChatState` snapshots differ materially. Running background tasks ignore
/// `elapsed_ms` ticks so the UI is not re-emitted solely for elapsed time; whenever an emit
/// does happen, callers still send the fresh `next` containing its live `elapsed_ms`.
pub(crate) fn chat_state_changed(prev: &ChatState, next: &ChatState) -> bool {
    let ChatState {
        id: p_id,
        title: p_title,
        harness: p_harness,
        codex_account: p_codex_account,
        folder: p_folder,
        retention: p_retention,
        activity: p_activity,
        turn_running: p_turn_running,
        restart_notice: p_restart_notice,
        continue_at: p_continue_at,
        handover: p_handover,
        waiting_replies: p_waiting_replies,
        agent_name: p_agent_name,
        for_this_chat_only: p_for_this_chat_only,
        messages_since_handover: p_messages_since_handover,
        continued_from: p_continued_from,
        editable_message_ids: p_editable_message_ids,
        problem: p_problem,
        storage_problem: p_storage_problem,
        doing: p_doing,
        opening: p_opening,
        catching_up: p_catching_up,
        steering: p_steering,
        stopping: p_stopping,
        saving_history: p_saving_history,
        can_retry_stop: p_can_retry_stop,
        links: p_links,
        queue: p_queue,
        held: p_held,
        queue_paused: p_queue_paused,
        workflow_guide: p_workflow_guide,
        workflow_guide_source: p_workflow_guide_source,
        context: p_context,
        settings: p_settings,
        unseen: p_unseen,
        muted: p_muted,
        pinned: p_pinned,
        has_composer: p_has_composer,
        automation_ended_without_work: p_automation_ended_without_work,
        read_through: p_read_through,
        trashed_links: p_trashed_links,
        commands: p_commands,
        sub_agents: p_sub_agents,
        background_tasks: p_background_tasks,
    } = prev;
    let ChatState {
        id: n_id,
        title: n_title,
        harness: n_harness,
        codex_account: n_codex_account,
        folder: n_folder,
        retention: n_retention,
        activity: n_activity,
        turn_running: n_turn_running,
        restart_notice: n_restart_notice,
        continue_at: n_continue_at,
        handover: n_handover,
        waiting_replies: n_waiting_replies,
        agent_name: n_agent_name,
        for_this_chat_only: n_for_this_chat_only,
        messages_since_handover: n_messages_since_handover,
        continued_from: n_continued_from,
        editable_message_ids: n_editable_message_ids,
        problem: n_problem,
        storage_problem: n_storage_problem,
        doing: n_doing,
        opening: n_opening,
        catching_up: n_catching_up,
        steering: n_steering,
        stopping: n_stopping,
        saving_history: n_saving_history,
        can_retry_stop: n_can_retry_stop,
        links: n_links,
        queue: n_queue,
        held: n_held,
        queue_paused: n_queue_paused,
        workflow_guide: n_workflow_guide,
        workflow_guide_source: n_workflow_guide_source,
        context: n_context,
        settings: n_settings,
        unseen: n_unseen,
        muted: n_muted,
        pinned: n_pinned,
        has_composer: n_has_composer,
        automation_ended_without_work: n_automation_ended_without_work,
        read_through: n_read_through,
        trashed_links: n_trashed_links,
        commands: n_commands,
        sub_agents: n_sub_agents,
        background_tasks: n_background_tasks,
    } = next;
    if p_background_tasks.len() != n_background_tasks.len() {
        return true;
    }
    p_id != n_id
        || p_title != n_title
        || p_harness != n_harness
        || p_codex_account != n_codex_account
        || p_folder != n_folder
        || p_retention != n_retention
        || p_activity != n_activity
        || p_turn_running != n_turn_running
        || p_restart_notice != n_restart_notice
        || p_continue_at != n_continue_at
        || p_handover != n_handover
        || p_waiting_replies != n_waiting_replies
        || p_agent_name != n_agent_name
        || p_for_this_chat_only != n_for_this_chat_only
        || p_messages_since_handover != n_messages_since_handover
        || p_continued_from != n_continued_from
        || p_editable_message_ids != n_editable_message_ids
        || p_problem != n_problem
        || p_storage_problem != n_storage_problem
        || p_doing != n_doing
        || p_opening != n_opening
        || p_catching_up != n_catching_up
        || p_steering != n_steering
        || p_stopping != n_stopping
        || p_saving_history != n_saving_history
        || p_can_retry_stop != n_can_retry_stop
        || p_links != n_links
        || p_queue != n_queue
        || p_held != n_held
        || p_queue_paused != n_queue_paused
        || p_workflow_guide != n_workflow_guide
        || p_workflow_guide_source != n_workflow_guide_source
        || p_context != n_context
        || p_settings != n_settings
        || p_unseen != n_unseen
        || p_muted != n_muted
        || p_pinned != n_pinned
        || p_has_composer != n_has_composer
        || p_automation_ended_without_work != n_automation_ended_without_work
        || p_read_through != n_read_through
        || p_trashed_links != n_trashed_links
        || p_commands != n_commands
        || p_sub_agents != n_sub_agents
        || p_background_tasks
            .iter()
            .zip(n_background_tasks.iter())
            .any(|(a, b)| background_task_changed(a, b))
}

/// Whether a row can read differently when earlier context becomes visible.
pub(crate) fn depends_on_history(item: &ChatItem) -> bool {
    match item {
        ChatItem::Interaction(_) => true,
        ChatItem::Tool(tool) => tool.name == AGENT_CHANGES_RECORD_NAME,
        ChatItem::Session(_)
        | ChatItem::Message(_)
        | ChatItem::Turn(_)
        | ChatItem::Notice(_)
        | ChatItem::SubAgentRun(_) => false,
    }
}

/// Every transcript item one history record gives: a turn gives its timing and, when
/// it ended other than by completing, its end marker.
pub fn items(
    record: &ChatItem,
    chat: &Chat,
    live: &ChatLive,
    fresh: Option<FreshHistory>,
    tracker: &Tracker,
) -> Vec<Item> {
    if let ChatItem::SubAgentRun(run) = record {
        return sub_agent_run_items(run, chat, tracker);
    }
    let timing = match record {
        ChatItem::Turn(turn) => Some(turn_item(turn, tracker.turn_harness(turn, chat))),
        _ => None,
    };
    let shown = item(record, chat, live, fresh, tracker);
    // The line belongs to its message: a message that has no row has no line either.
    let handover = match record {
        ChatItem::Message(message) if shown.is_some() => message
            .handover
            .as_deref()
            .and_then(|handover| handover_view::divider(message, handover)),
        _ => None,
    };
    timing.into_iter().chain(handover).chain(shown).collect()
}

/// A sub-agent's `owner` on a Step: the native ID as given.
#[cfg(test)]
fn owner_of(native_id: &str) -> ChatOwner {
    ChatOwner::SubAgent {
        native_id: native_id.to_owned(),
    }
}

/// A run's ID in the view: the "turn" of the sub-agent that its items belong to.
fn run_id(native_id: &str, run: Option<&ChatSubAgentRun>) -> String {
    format!("{native_id}:run-{}", run.map_or(1, |run| run.run))
}

fn status_word(state: ChatSubAgentState) -> &'static str {
    match state {
        ChatSubAgentState::Running => "running",
        ChatSubAgentState::Completed => "completed",
        ChatSubAgentState::Failed => "failed",
        ChatSubAgentState::Stopped => "stopped",
        ChatSubAgentState::Lost => "lost",
    }
}

fn stopper_word(stopper: ChatSubAgentStopper) -> &'static str {
    match stopper {
        ChatSubAgentStopper::Person => "person",
        ChatSubAgentStopper::Ticketd => "ticketd",
        ChatSubAgentStopper::MainAgent => "main_agent",
    }
}

fn failed_detail(state: ChatSubAgentState, detail: Option<&str>) -> Option<String> {
    (state == ChatSubAgentState::Failed)
        .then_some(detail)
        .flatten()
        .map(str::trim)
        .filter(|detail| !detail.is_empty())
        .map(str::to_owned)
}

/// What one run of a sub-agent gives the transcript: its row in the transcript of the agent
/// that started it, the run as a turn of the sub-agent's own, and a note when it failed.
fn sub_agent_run_items(run: &ChatSubAgentRun, chat: &Chat, tracker: &Tracker) -> Vec<Item> {
    let native = run.sub_agent.as_str();
    let this_run = run_id(native, Some(run));
    let mut items = Vec::new();
    if !run.terminal_only {
        // The row sits where the agent that started it works: a nested sub-agent's in its
        // parent's run, a direct one's in the main agent's turn.
        let parent = tracker
            .sub_agent(native)
            .and_then(|record| record.parent.as_deref());
        let (owner, row_turn) = match parent {
            Some(parent) => (
                Some(parent.to_owned()),
                Some(run_id(parent, tracker.run_at(parent, run.position))),
            ),
            None => (None, run.turn_id.clone()),
        };
        items.push(Item::SubAgent {
            id: format!("{native}:row-{}", run.run),
            at: run.started_at.clone(),
            turn_id: row_turn,
            owner,
            sub_agent: native.to_owned(),
            run: run.run,
            status: status_word(run.state),
            stopped_by: run.stopped_by.map(stopper_word),
            stop_reason: run.stop_reason.clone(),
            detail: failed_detail(run.state, run.detail.as_deref()),
            started_at: run.started_at.clone(),
            ended_at: run.ended_at.clone(),
        });
    }
    items.push(Item::Turn {
        id: format!("turn:{this_run}"),
        at: run.started_at.clone(),
        turn_id: this_run.clone(),
        started_at: run.started_at.clone(),
        ended_at: run.ended_at.clone(),
        outcome: match run.state {
            ChatSubAgentState::Running => "active",
            ChatSubAgentState::Completed => "completed",
            ChatSubAgentState::Failed => "failed",
            ChatSubAgentState::Stopped => "stopped",
            ChatSubAgentState::Lost => "lost",
        },
        harness: Some(
            HandoverParty::named(
                None,
                tracker.harness_at(run.turn_id.as_deref(), run.position, chat),
            )
            .harness,
        ),
        model: None,
        owner: Some(native.to_owned()),
        origin: None,
    });
    if run.state == ChatSubAgentState::Failed {
        let harness = harness_name(tracker.harness_at(run.turn_id.as_deref(), run.position, chat));
        items.push(Item::Marker {
            id: format!("{this_run}:end"),
            at: run
                .ended_at
                .clone()
                .unwrap_or_else(|| run.started_at.clone()),
            reason: "failed",
            message: run
                .detail
                .as_deref()
                .map(|detail| format!("{harness} ended it with an error: {detail}")),
            turn_id: Some(this_run),
            owner: Some(native.to_owned()),
            count: None,
            usage_limit: None,
        });
    }
    items
}

/// The name the harness gives the model: the live session's list of models, else the
/// name the host recorded for a sub-agent when it started (a list is gone once ticketd
/// restarted), else the id as reported; `None` when none was reported.
pub(crate) fn model_label(
    reported: Option<&str>,
    recorded: Option<&str>,
    live: &ChatLive,
) -> Option<String> {
    let reported = reported.filter(|model| !model.is_empty())?;
    let options = live
        .settings
        .as_deref()
        .and_then(|settings| settings.reported.model.as_ref())
        .map(|setting| setting.options.as_slice())
        .unwrap_or_default();
    Some(
        ticketd_chat_host::model_display_name(reported, options)
            .or_else(|| recorded.filter(|name| !name.is_empty()).map(str::to_owned))
            .unwrap_or_else(|| reported.to_owned()),
    )
}

fn sub_agent_model_from(
    model: Option<&str>,
    model_name: Option<&str>,
    harness: &str,
    live: &ChatLive,
) -> Option<String> {
    let reports_model = descriptor(harness).is_none_or(|descriptor| descriptor.sub_agents.model);
    model_label(model.filter(|_| reports_model), model_name, live)
}

/// The model a sub-agent's own frames reported, as the ticket's label names it.
pub(crate) fn sub_agent_model(
    record: &ChatSubAgent,
    harness: &str,
    live: &ChatLive,
) -> Option<String> {
    sub_agent_model_from(
        record.said("model").as_deref(),
        record.said("model_name").as_deref(),
        harness,
        live,
    )
}

/// The model the Chat's live session reports for the main agent, as the session names it.
pub(crate) fn main_agent_model(live: &ChatLive) -> Option<String> {
    let model = live.settings.as_deref()?.reported.model.as_ref()?;
    let id = model.answered_by.as_deref().or(model.current.as_deref());
    model_label(id, None, live)
}

/// What a running Step is doing in a few words ("Running npm test -- rate-limit"), for a
/// line that says what an agent does now.
pub(crate) fn running_words(tool: &ChatTool, harness: &str, chat: &Chat) -> Option<String> {
    step_headline(tool, harness, chat, true)
}

fn step_headline(tool: &ChatTool, harness: &str, chat: &Chat, active: bool) -> Option<String> {
    const LIMIT: usize = 60;
    let step = steps_while(tool, harness, chat, None, active)
        .into_iter()
        .next()?;
    if let Some(description) = step.description.as_deref().and_then(first_line_of) {
        return Some(cut_at_word(&description, LIMIT));
    }
    if step.ticketd.is_some() {
        return Some(cut_at_word(&step.target, LIMIT));
    }
    let what = step
        .command
        .clone()
        .or_else(|| step.targets.first().map(|target| target.text.clone()))
        .filter(|what| !what.is_empty())
        .unwrap_or_else(|| step.target.clone());
    let what = cut_at_word(first_line_of(&what).as_deref().unwrap_or(&what), LIMIT);
    let (running, done, otherwise) = match step.kind {
        "run" => ("Running", "Ran", "Run"),
        "read" => ("Reading", "Read", "Read"),
        "search" => ("Searching for", "Searched for", "Search for"),
        "edit" => ("Editing", "Edited", "Edit"),
        "create" => ("Creating", "Created", "Create"),
        "delete" => ("Deleting", "Deleted", "Delete"),
        "web" => ("Browsing", "Browsed", "Browse"),
        _ => ("Using", "Used", "Use"),
    };
    let verb = match step.state {
        "running" => running,
        "done" => done,
        _ => otherwise,
    };
    Some(format!("{verb} {what}"))
}

/// The Harness a sub-agent ran in: the one of the Turn its first run began in.
pub(crate) fn sub_agent_harness<'a>(
    harnesses: &'a TurnHarnesses,
    record: &ChatSubAgent,
    chat: &'a Chat,
) -> &'a str {
    record.runs.first().map_or(chat.harness.as_str(), |run| {
        harnesses.of(run.turn_id.as_deref(), run.position, &chat.harness)
    })
}

/// A sub-agent as the screens read it, or `None` when it has no run yet.
fn sub_agent_view(
    record: &ChatSubAgent,
    parsed: Option<&ParsedSubAgentPayload>,
    harness: &str,
    live: &ChatLive,
    linked_tickets: &[SubAgentLinkedTicket],
) -> Option<SubAgentView> {
    let latest = record.latest()?;
    let support = descriptor(harness).map(|descriptor| descriptor.sub_agents);
    let capabilities = support.map_or(
        SubAgentCapabilities {
            brief: true,
            text: true,
            reasoning: true,
            model: true,
            usage: false,
            end: true,
            stop: false,
            resume: false,
            direct_message: false,
        },
        |support| SubAgentCapabilities {
            brief: support.supported && support.brief,
            text: support.supported && support.text,
            reasoning: support.supported && support.reasoning,
            model: support.supported && support.model,
            usage: support.supported && support.usage,
            end: support.supported && support.end,
            // Only while it runs: in the background, in a session that is live.
            stop: support.supported
                && support.stop
                && latest.state == ChatSubAgentState::Running
                && record.background
                && live.sub_agents > 0,
            resume: support.supported && support.resume,
            direct_message: support.supported
                && support.direct_message
                && live.running
                && live.sub_agent_direct_input.contains(&record.native_id),
        },
    );
    let owned_parsed;
    let parsed = match parsed {
        Some(cached) => cached,
        None => {
            owned_parsed = ParsedSubAgentPayload::parse(&record.payload);
            &owned_parsed
        }
    };
    Some(SubAgentView {
        id: record.native_id.clone(),
        native_id: record.native_id.clone(),
        parent: record.parent.clone(),
        title: parsed.title.clone(),
        kind: parsed.kind.clone(),
        model: sub_agent_model_from(
            parsed.model.as_deref(),
            parsed.model_name.as_deref(),
            harness,
            live,
        ),
        status: status_word(latest.state),
        stopped_by: latest.stopped_by.map(stopper_word),
        stop_reason: latest.stop_reason.clone(),
        detail: failed_detail(latest.state, latest.detail.as_deref()),
        result: None,
        started_at: latest.started_at.clone(),
        ended_at: latest.ended_at.clone(),
        runs: record.runs.len(),
        current_step: None,
        steps_count: Some(0),
        files_changed: Some(0),
        folder: None,
        files: Vec::new(),
        usage: capabilities.usage.then(|| parsed.usage.clone()).flatten(),
        brief: Some(BriefView {
            text: parsed.prompt.clone().filter(|_| capabilities.brief),
            source: if record.parent.is_some() {
                "sub_agent"
            } else {
                "main_agent"
            },
        }),
        background: record.background,
        capabilities,
        linked_tickets: linked_tickets.to_vec(),
    })
}

fn home_folder() -> Option<String> {
    std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .ok()
}

pub fn retention(chat: &Chat) -> &'static str {
    if chat.trashed {
        "trashed"
    } else if chat.archived {
        "archived"
    } else {
        "active"
    }
}

fn activity(live: &ChatLive, tracker: &Tracker) -> &'static str {
    match live.activity {
        Activity::Working => "working",
        Activity::WaitingForYou => "waiting",
        // Saved history is not evidence of running work: with no live state the last
        // turn's recorded outcome is all there is to show.
        Activity::Idle => match tracker.last_turn.as_ref().map(|turn| turn.state) {
            Some(ChatTurnState::Failed) => "failed",
            Some(ChatTurnState::Interrupted | ChatTurnState::Unknown) => "interrupted",
            Some(ChatTurnState::Active | ChatTurnState::Completed) | None => "idle",
        },
    }
}

/// A harness failure in the Chat screens' terms, with what the person needs to recover.
fn harness_problem(harness: &str, kind: ProblemKind, message: Option<String>) -> Problem {
    let setup = matches!(
        kind,
        ProblemKind::NotInstalled
            | ProblemKind::IncompatibleVersion
            | ProblemKind::PermissionUnavailable
    );
    let sign_in = if kind == ProblemKind::LoginRequired {
        descriptor(harness)
    } else {
        None
    };
    // The notice already gives the sign-in instructions from the problem kind
    // and command. Keep any message that adds something to those instructions.
    let message =
        message.filter(|text| sign_in.is_none_or(|descriptor| text != descriptor.sign_in_guidance));
    let help = help_url(harness).filter(|_| setup);
    Problem {
        kind: kind.into(),
        message,
        history_recovery: if kind == ProblemKind::NativeHistoryUnavailable {
            history_recovery(harness)
        } else {
            None
        },
        command: sign_in.map(|descriptor| descriptor.sign_in_command.to_owned()),
        help_url: help.map(str::to_owned),
        ..Problem::default()
    }
}

impl Problem {
    /// What New Chat tells about a harness that is not ready, from what its probe found.
    pub fn for_harness(name: &str, kind: ChatProblemKind, found: &HarnessFound) -> Self {
        Self {
            kind,
            message: found.message.clone(),
            command: found.command.clone(),
            help_url: found.help_url.clone(),
            path: found.path.clone(),
            ..Self::default()
        }
        .worded(name)
    }

    /// Fills in what follows from the kind: the title in the harness's name, and
    /// whether it stops the next message.
    fn worded(self, harness: &str) -> Self {
        Self {
            title: self.kind.title(harness, self.past),
            blocks_send: !self.past && self.kind.blocks_send(),
            ..self
        }
    }
}

/// What a harness probe found, as its notice needs it.
pub struct HarnessFound {
    pub message: Option<String>,
    pub command: Option<String>,
    pub help_url: Option<String>,
    pub path: Option<String>,
}

/// The Chat's problem, worded for its harness.
fn problem(
    chat: &Chat,
    live: &ChatLive,
    tracker: &Tracker,
    around: &Surroundings,
) -> Option<Problem> {
    found_problem(chat, live, tracker, around).map(|problem| {
        // What is told as past happened in the Turn that failed, on its Harness.
        let harness = match tracker.failed_turn() {
            Some(turn) if problem.past => tracker.turn_harness(turn, chat),
            _ => &chat.harness,
        };
        problem.worded(harness_name(harness))
    })
}

fn storage_problem(detail: &str) -> Problem {
    Problem {
        kind: ChatProblemKind::Failed,
        message: Some(format!(
            "Chat storage failed, so no new work is accepted: {detail}"
        )),
        ..Problem::default()
    }
}

fn found_problem(
    chat: &Chat,
    live: &ChatLive,
    tracker: &Tracker,
    around: &Surroundings,
) -> Option<Problem> {
    let failed = |message: String| Problem {
        kind: ChatProblemKind::Failed,
        message: Some(message),
        ..Problem::default()
    };
    if around.folder_missing {
        return Some(Problem {
            kind: ChatProblemKind::FolderMissing,
            path: Some(chat.execution_folder.clone()),
            ..Problem::default()
        });
    }
    if let Some(Uncertain {
        id: message_id,
        refused,
        ..
    }) = tracker.offered()
    {
        return Some(Problem {
            kind: ChatProblemKind::UncertainDelivery,
            message: refused.as_ref().map(|reason| {
                format!(
                    "You asked to send it again and {} did not accept that: {reason}.",
                    harness_name(&chat.harness)
                )
            }),
            message_id: Some(message_id.clone()),
            ..Problem::default()
        });
    }
    let unconfirmed = |message: Option<String>| Problem {
        kind: ChatProblemKind::StopUnconfirmed,
        message,
        ..Problem::default()
    };
    match &live.problem {
        Some(ChatProblem::OpenFailed { problem, .. }) => Some(harness_problem(
            &chat.harness,
            problem.kind,
            Some(problem.message.clone()),
        )),
        // The turn it cut short already carries the loss as its marker; say it once.
        Some(ChatProblem::RuntimeLost { detail })
            if tracker.last_turn.as_ref().is_some_and(|turn| {
                matches!(
                    TurnEnding::of(turn),
                    Some(TurnEnding::ContactLost(Some(lost))) if lost == *detail
                )
            }) =>
        {
            None
        }
        Some(ChatProblem::RuntimeLost { detail }) => Some(failed(format!(
            "Contact with the harness was lost: {detail}"
        ))),
        // Whether the message is in the queue depends on what the person decided
        // about it, so it is said only when the queue holds something.
        Some(ChatProblem::DispatchRefused { detail }) if around.queue.is_empty() => Some(failed(
            format!("The harness did not accept the message: {detail}"),
        )),
        Some(ChatProblem::DispatchRefused { detail }) => Some(failed(format!(
            "The harness did not accept the message, so it is back in the queue: {detail}"
        ))),
        Some(ChatProblem::StorageFailed { detail }) => Some(storage_problem(detail)),
        Some(ChatProblem::CleanupUnconfirmed { reason }) => Some(unconfirmed(Some(reason.clone()))),
        None if live.stop == Some(StopState::Unconfirmed) => Some(unconfirmed(None)),
        // Nothing is live: why the last turn stopped is what there is to say. It is
        // told as past, because nothing shows the condition still holds.
        None => {
            let turn = tracker.failed_turn().filter(|turn| {
                live.activity == Activity::Idle && around.checked_turn.as_ref() != Some(&turn.id)
            })?;
            let TurnEnding::Failed {
                kind,
                message,
                resets_at,
            } = TurnEnding::of(turn)?
            else {
                return None;
            };
            Some(Problem {
                resets_at: resets_at.filter(|_| kind == ProblemKind::QuotaExhausted),
                past: true,
                ..harness_problem(tracker.turn_harness(turn, chat), kind, message)
            })
        }
    }
}

/// What is known about the settings in effect: ticketd sets none, and shows what the
/// harness itself reported for this Chat's latest session.
fn permissions(name: &str, reported: Option<&str>) -> String {
    let own =
        format!("Uses your own {name} settings and permissions. ticketd changes none of them.");
    let Some(reported) = reported else {
        return format!("{own} {name} has not reported the settings in effect.");
    };
    let fields: Vec<String> = match serde_json::from_str(reported) {
        Ok(serde_json::Value::Object(fields)) => fields
            .iter()
            .filter_map(|(key, value)| {
                let value = match value {
                    serde_json::Value::String(text) => text.clone(),
                    serde_json::Value::Number(_) | serde_json::Value::Bool(_) => value.to_string(),
                    _ => return None,
                };
                Some(format!("{} {value}", key.replace('_', " ")))
            })
            .collect(),
        _ => vec![reported.chars().take(300).collect()],
    };
    format!("{own} {name} reported: {}.", fields.join(", "))
}

fn last_component(path: &str) -> String {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
        .to_owned()
}

pub(crate) fn title(chat: &Chat) -> String {
    chat.title.clone().unwrap_or("Untitled Chat".to_owned())
}

/// The longest title a Chat is given from its first line.
pub const TITLE_LIMIT: usize = 80;

/// `text` as it is when it fits `limit` characters, else cut at a word and ended with
/// "…", the whole result within `limit`. One long word is cut where it stands.
pub fn cut_at_word(text: &str, limit: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= limit {
        return text.to_owned();
    }
    let room = limit.saturating_sub(1);
    let head: String = chars[..room].iter().collect();
    // The next character starts a word: the head already ends at one.
    if chars[room].is_whitespace() {
        return ellipsis(&head);
    }
    ellipsis(before_last_word(&head))
}

/// `text` cut short: without the dash, colon, comma or semicolon its last word was
/// followed by, then "…".
fn ellipsis(text: &str) -> String {
    let text = text.trim_end_matches(|c: char| c.is_whitespace() || "-–—:,;".contains(c));
    format!("{text}…")
}

/// `text` without its last, possibly partial, word; all of it when it has only one.
fn before_last_word(text: &str) -> &str {
    match text.trim_end().rfind(char::is_whitespace) {
        Some(at) if at > 0 => text[..at].trim_end(),
        _ => text,
    }
}

/// How a Chat started from a ticket begins, "Work on T-12: <title>". The UI writes
/// that first line (`WORK_ON_LEAD` in `src/features/chats/ticket-chat.ts`) and
/// `display_title` reads it back. Change both together.
pub(crate) const WORK_ON_LEAD: &str = "Work on ";

/// Whether the stored title is long enough to be a cut of the first line (a title a
/// word cut ended says so with "…", and a shorter one was never cut). The first
/// message is read only for these.
pub(crate) fn title_may_be_cut(chat: &Chat) -> bool {
    !chat.title_is_custom
        && chat
            .title
            .as_deref()
            .is_some_and(|title| title.chars().count() >= TITLE_LIMIT - 1 && !title.ends_with('…'))
}

/// The first line of a Chat's first message, which its title is made from.
pub(crate) fn first_line_of(message: &str) -> Option<String> {
    message.trim().lines().next().map(str::to_owned)
}

/// Whether `line` is a ticket's title followed by the prompt: the title, then ": " or
/// " - " (or that cut short), as "Work on <reference>: <title><separator><prompt>".
fn names_title(line: &str, title: &str) -> bool {
    !title.is_empty()
        && line.strip_prefix(title).is_some_and(|after| {
            let after = after.trim_end_matches('…');
            after.starts_with(": ") || after.starts_with(" - ") || matches!(after, ":" | " -" | " ")
        })
}

/// The title the Chat view shows (U-chat titles). A title that starts with
/// "Work on <reference>: " for a ticket linked to the Chat is the rest of the line,
/// and the ticket's own title when the stored line was cut short of it. A title the
/// old 80-character limit cut mid-word, which is a strict prefix of the first line,
/// is cut again at a word. Nothing stored changes.
pub(crate) fn display_title(chat: &Chat, around: &Surroundings) -> String {
    let stored = title(chat);
    if chat.title_is_custom {
        return stored;
    }
    let Some(chat_title) = chat.title.as_deref() else {
        return stored;
    };
    // The limit cut it: the first line goes on past it. A title of the limit's length
    // that is the whole line was never cut; one that lost a trimmed space still is.
    let rest_of_line = around
        .first_line
        .as_deref()
        .and_then(|line| line.strip_prefix(chat_title))
        .filter(|rest| !rest.is_empty());
    let cut = rest_of_line.is_some();
    // It ended at a word's end, so that word is whole.
    let at_word_end = rest_of_line.is_some_and(|rest| rest.starts_with(char::is_whitespace))
        || chat_title.ends_with(char::is_whitespace);
    let ticket = around.links.iter().find_map(|link| match link {
        LinkedRecord::Ticket {
            reference, title, ..
        } => chat_title
            .strip_prefix(&format!("{WORK_ON_LEAD}{reference}: "))
            .filter(|rest| !rest.trim().is_empty())
            .map(|rest| (rest, title.as_str())),
        LinkedRecord::Document { .. }
        | LinkedRecord::Project { .. }
        | LinkedRecord::Plan { .. } => None,
    });
    let (rest, ticket_title) = match ticket {
        Some((rest, ticket_title)) => (rest, Some(ticket_title)),
        None => (chat_title, None),
    };
    // A line a cut ended, and its ticket's title that goes on from it; or a line that
    // starts with the ticket's title and goes on with the prompt ("<title>: <prompt>").
    let ended = rest.trim_end_matches('…');
    if let Some(full) = ticket_title.filter(|full| {
        ((cut || ended.len() < rest.len()) && full.starts_with(ended)) || names_title(rest, full)
    }) {
        return cut_at_word(full, TITLE_LIMIT);
    }
    if cut {
        let whole = rest.trim_end();
        if at_word_end && whole.chars().count() < TITLE_LIMIT {
            return ellipsis(whole);
        }
        return ellipsis(before_last_word(rest));
    }
    rest.to_owned()
}

/// The source while its message is on the way to another Harness.
fn working(around: &Surroundings) -> Option<&handover_view::Working> {
    around.handover.as_deref()?.working.as_deref()
}

pub fn chat_state(
    chat: &Chat,
    live: &ChatLive,
    tracker: &Tracker,
    around: &Surroundings,
) -> ChatState {
    let working = working(around);
    let shown = working.map_or(chat.harness.as_str(), |source| source.harness.as_str());
    let name = harness_name(shown);
    let activity = activity(live, tracker);
    let opening = opening(activity, live.opening);
    let problem = problem(chat, live, tracker, around);
    let problem = problem.or_else(|| {
        let (turn, title) = tracker.interrupted_turn()?;
        if activity != "interrupted" || around.checked_turn.as_ref() == Some(&turn.id) {
            return None;
        }
        Some(Problem {
            title: title.to_owned(),
            message: Some("Work already saved is kept.".to_owned()),
            past: true,
            ..Problem::default()
        })
    });
    let storage_problem = match (&live.problem, &problem) {
        (Some(ChatProblem::StorageFailed { detail }), Some(primary))
            if matches!(
                primary.kind,
                ChatProblemKind::FolderMissing | ChatProblemKind::UncertainDelivery
            ) =>
        {
            Some(storage_problem(detail).worded(name))
        }
        _ => None,
    };
    let has_composer = !chat.trashed
        && !around.automation_ended_without_work
        && !problem
            .as_ref()
            .is_some_and(|problem| !problem.past && problem.kind.removes_composer());
    ChatState {
        id: chat.id.clone(),
        codex_account: working
            .map_or(chat.codex_account.as_ref(), |source| {
                source.account.as_ref()
            })
            .map(|account| CodexAccountView {
                id: account.id,
                // The name read for this computer is that of the Chat's own sign-in.
                name: around
                    .local_codex_name
                    .clone()
                    .filter(|_| working.is_none())
                    .unwrap_or_else(|| account.name.clone()),
                can_restore: account.recovery.is_some(),
            }),
        title: display_title(chat, around),
        harness: HarnessRef {
            id: shown.to_owned(),
            name: name.to_owned(),
            mark_id: descriptor(shown).map(|descriptor| descriptor.mark_id),
            permissions: Some(permissions(
                name,
                working.map_or(chat.effective_settings.as_deref(), |source| {
                    source.settings.as_deref()
                }),
            )),
        },
        folder: Folder {
            path: chat.execution_folder.clone(),
            name: last_component(&chat.execution_folder),
            managed: chat.folder_managed,
            missing: around.folder_missing,
            shared_with: around.shared_with.clone(),
            branch: around.branch.as_ref().map(BranchView::from),
            project: around.project.clone(),
        },
        retention: retention(chat),
        activity,
        // Sub-agents may be starting, running, or waiting for approval. The main agent
        // may also be about to resume. None of these is a Main Chat turn.
        turn_running: (matches!(activity, "working" | "waiting")
            && chat.active_turn.is_none()
            && opening.is_none()
            && !live.delivery_unconfirmed
            && live.sending.is_empty()
            && (live.sub_agents > 0 || live.sub_agent_starting || live.waking))
            .then_some(false),
        restart_notice: (!chat.restart_notice.is_empty()
            || !around.background_restart_notice.is_empty())
        .then(|| RestartNotice {
            sub_agents: chat.restart_notice.clone(),
            background_tasks: around.background_restart_notice.clone(),
            resume: descriptor(shown).is_some_and(|descriptor| descriptor.sub_agents.resume),
        }),
        problem,
        continue_at: chat.continue_at.clone(),
        handover: around
            .handover
            .as_deref()
            .map(|saved| handover_view::now(saved, chat, live)),
        waiting_replies: around.waiting_replies.clone(),
        agent_name: around
            .handed_to
            .as_ref()
            .and_then(|owner| owner.agent.as_ref())
            .map(|agent| agent.name.clone()),
        for_this_chat_only: around
            .handed_to
            .as_ref()
            .is_some_and(|owner| owner.for_this_chat_only),
        messages_since_handover: around.messages_since_handover,
        continued_from: around.continued_from.clone(),
        editable_message_ids: around.editable_message_ids.clone(),
        storage_problem,
        doing: chat
            .active_turn
            .as_ref()
            .filter(|_| activity == "working" && opening.is_none())
            .map(|turn| Doing {
                label: "Working".to_owned(),
                since: turn.started_at.clone(),
            }),
        opening,
        catching_up: false,
        steering: Steering {
            available: working.is_none() && live.steering.is_some(),
            images_refused: live.steering_images_refused,
            interrupts_tools: live.steering_interrupts_tools,
            // Said beside Steer, so the person knows what it does before choosing it.
            effect: live.steering.filter(|_| working.is_none()).map(|steering| {
                if steering.interrupts_tools {
                    format!("May interrupt tools {name} is running")
                } else {
                    "Joins after the current tool finishes".to_owned()
                }
            }),
        },
        stopping: matches!(
            live.stop,
            Some(StopState::Requested | StopState::Acknowledged)
        ),
        saving_history: live.saving
            && !matches!(live.problem, Some(ChatProblem::StorageFailed { .. })),
        can_retry_stop: live.can_retry_stop,
        links: around.links.clone(),
        queue: around.queue.clone(),
        held: around.held.clone(),
        queue_paused: chat.queue_paused
            || around
                .queue
                .iter()
                .find(|message| !message.editing)
                .is_some_and(|message| live.prepared_queue_edits.contains(&message.id)),
        workflow_guide: around.frozen_workflow_guide.guide.clone(),
        workflow_guide_source: around.frozen_workflow_guide.source.clone(),
        context: chat_reports::context(live).filter(|_| working.is_none()),
        settings: chat_reports::settings(live).filter(|_| working.is_none()),
        unseen: chat.marked_unread
            || tracker
                .last_turn
                .as_ref()
                .is_some_and(|turn| chat.unseen(turn)),
        muted: chat.muted,
        pinned: chat.pinned,
        has_composer,
        automation_ended_without_work: around.automation_ended_without_work,
        read_through: chat.read_through.clone(),
        trashed_links: around.trashed_links.clone(),
        commands: live
            .commands
            .iter()
            .filter(|_| working.is_none())
            .map(|command| CommandView {
                name: command.name.clone(),
                description: command.description.clone(),
            })
            .collect(),
        sub_agents: tracker.sub_agent_views_with_links(chat, live, &around.sub_agent_links),
        background_tasks: tracker
            .background_task_views(chat)
            .into_iter()
            .map(|mut task| {
                // One without a name ran on the Chat's Harness, which is not the one shown.
                if working.is_some() {
                    task.harness_name
                        .get_or_insert_with(|| harness_name(&chat.harness).to_owned());
                }
                task
            })
            .collect(),
    }
}

fn background_stopper_word(stopper: BackgroundTaskStopper) -> &'static str {
    match stopper {
        BackgroundTaskStopper::Person => "person",
        BackgroundTaskStopper::Ticketd => "ticketd",
        BackgroundTaskStopper::MainAgent => "main_agent",
        BackgroundTaskStopper::Harness => "harness",
    }
}

/// Whether the harness can stop one task alone and this one still runs.
pub fn background_task_stoppable(task: &ChatBackgroundTask, harness: &str) -> bool {
    task.state == BackgroundTaskState::Running
        && descriptor(harness).is_some_and(|descriptor| {
            descriptor.background_tasks.supported && descriptor.background_tasks.stop
        })
}

/// A Chat's background tasks, oldest first, as the screens read them at `now`.
fn background_task_views(
    tasks: &[ChatBackgroundTask],
    chat: &Chat,
    harnesses: &TurnHarnesses,
    now: chrono::DateTime<chrono::Utc>,
) -> Vec<BackgroundTaskView> {
    let moment = |text: &str| {
        chrono::DateTime::parse_from_rfc3339(text)
            .ok()
            .map(|at| at.with_timezone(&chrono::Utc))
    };
    tasks
        .iter()
        .map(|task| {
            let running = task.state == BackgroundTaskState::Running;
            let harness = harnesses.of(task.turn_id.as_deref(), task.position, &chat.harness);
            let (source, available) = background_task_output::source(task, harness);
            let elapsed = moment(&task.started_at).and_then(|started| {
                let until = if running {
                    Some(now)
                } else {
                    task.ended_at.as_deref().and_then(moment)
                }?;
                u64::try_from((until - started).num_milliseconds()).ok()
            });
            BackgroundTaskView {
                id: task.id.clone(),
                native_id: task.native_id.clone(),
                kind: task.kind.as_str(),
                state: task.state.as_str(),
                owner: task.owner.clone(),
                tool_id: task.tool_id.clone(),
                title: task.title.clone().unwrap_or_default(),
                command: task.command.clone(),
                summary: task.summary.clone(),
                stopped_by: task
                    .stopped_by
                    .filter(|_| task.state == BackgroundTaskState::Stopped)
                    .map(background_stopper_word),
                stop_reason: task.stop_reason.clone(),
                started_at: task.started_at.clone(),
                ended_at: task.ended_at.clone(),
                elapsed_ms: elapsed,
                stoppable: background_task_stoppable(task, harness),
                output_available: available,
                output_source: source.word(),
                output_file: task.output_file.clone(),
                exit_code: task.exit_code,
                harness_name: (harness != chat.harness).then(|| harness_name(harness).to_owned()),
            }
        })
        .collect()
}

/// Work the host reports as waiting on a session that has not started a turn yet is
/// that session opening, until the turn runs. A fresh session for an existing Chat
/// starts one, like a new Chat.
fn opening(activity: &str, origin: Option<ChatSessionOrigin>) -> Option<&'static str> {
    match origin.filter(|_| activity == "working")? {
        ChatSessionOrigin::NativeResume => Some("resume"),
        ChatSessionOrigin::New | ChatSessionOrigin::FreshSession => Some("start"),
    }
}

/// A sub-agent's title as a request card names it: cut at about 40 characters.
fn cut_title(title: &str) -> String {
    const LIMIT: usize = 40;
    if title.chars().count() <= LIMIT {
        return title.to_owned();
    }
    let kept: String = title.chars().take(LIMIT - 1).collect();
    format!("{}…", kept.trim_end())
}

/// The requests a sub-agent asked that wait for the person, with who asked and the card's
/// title: what the Chats list and a notification say.
fn asking(chat: &Chat, live: &ChatLive, tracker: &Tracker, harness: &str) -> Vec<Asking> {
    live.interactions
        .iter()
        .filter_map(|waiting| {
            let request = tracker.pending.get(&waiting.interaction_id)?;
            let ChatOwner::SubAgent { native_id } = &request.owner else {
                return None;
            };
            // The owner can be known before the sub-agent's named record is saved.
            let agent = tracker
                .sub_agent(native_id)
                .filter(|agent| agent.latest().is_some());
            let rows = request
                .tool_id
                .as_deref()
                .and_then(|id| tracker.tool(id))
                .map(|tool| tracker.tool_steps(tool, chat))
                .unwrap_or_default();
            let Item::Request { title, subject, .. } = self::request(request, live, harness, &rows)
            else {
                return None;
            };
            let asker =
                agent.map_or_else(|| "Sub-agent".to_owned(), |agent| cut_title(&agent.title()));
            let card = [
                Some(asker.as_str()),
                Some(title.as_str()),
                subject.as_deref(),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
            Some(Asking {
                interaction_id: waiting.interaction_id.clone(),
                asker,
                card,
            })
        })
        .collect()
}

fn quota_ready(chat: &Chat, tracker: &Tracker, problem: Option<&Problem>, now: i64) -> bool {
    if chat.archived || chat.trashed || chat.continue_at.is_some() {
        return false;
    }
    if let Some(turn) = tracker.last_turn.as_ref()
        && let Some(TurnEnding::Failed {
            kind: ProblemKind::QuotaExhausted,
            resets_at,
            ..
        }) = TurnEnding::of(turn)
    {
        return turn.position > chat.attention_dismissed_through
            && resets_at.is_none_or(|reset| reset <= now);
    }
    problem.is_some_and(|problem| {
        problem.kind == ChatProblemKind::UsageLimit
            && problem.resets_at.is_none_or(|reset| reset <= now)
    })
}

fn current_work(chat: &Chat, tracker: &Tracker) -> Option<String> {
    let active = chat.active_turn.as_ref().map(|turn| turn.id.as_str());
    let plan_step = active.and_then(|id| {
        tracker
            .reports
            .values()
            .filter(|tool| tool.turn_id.as_deref() == Some(id))
            .filter_map(|tool| Some((tool.position, chat_reports::plan_record(tool)?)))
            .max_by_key(|(position, _)| *position)?
            .1
            .steps
            .into_iter()
            .find(|step| step.status == ticketd_chat_host::PlanStepStatus::InProgress)
    });
    if let Some(step) = plan_step {
        return Some(step.active_label.unwrap_or(step.text));
    }
    let main_steps = || {
        tracker
            .turn_tools
            .values()
            .map(|kept| &kept.tool)
            .filter(|tool| {
                tool.name != CONTEXT_RECORD_NAME
                    && tool.name != AGENT_CHANGES_RECORD_NAME
                    && matches!(tool.owner, ChatOwner::Main)
                    && !tracker.starts_sub_agent(tool, chat)
            })
    };
    let harness =
        |tool: &ChatTool| tracker.harness_at(tool.turn_id.as_deref(), tool.position, chat);
    if let Some(tool) = main_steps()
        .filter(|tool| {
            active.is_some_and(|id| tool.turn_id.as_deref() == Some(id))
                && tool.state == ChatToolState::Running
        })
        .max_by_key(|tool| tool.position)
    {
        return running_words(tool, harness(tool), chat);
    }
    let working = tracker
        .sub_agents
        .iter()
        .filter_map(ChatSubAgent::latest)
        .filter(|run| run.state == ChatSubAgentState::Running)
        .count();
    match working {
        0 => main_steps()
            .max_by_key(|tool| tool.position)
            .and_then(|tool| step_headline(tool, harness(tool), chat, false)),
        1 => Some("1 sub-agent working".to_owned()),
        _ => Some(format!("{working} sub-agents working")),
    }
}

pub fn summary(chat: &Chat, live: &ChatLive, tracker: &Tracker, around: &Surroundings) -> Summary {
    let first_change = tracker.first_change();
    let activity = activity(live, tracker);
    let mut problem = problem(chat, live, tracker, around);
    let working = working(around);
    let shown = working.map_or(chat.harness.as_str(), |source| source.harness.as_str());
    let harness = harness_name(shown);
    let asking = asking(chat, live, tracker, harness);
    let mut status = attention::status(&Facts {
        asking: &asking,
        chat,
        harness,
        live,
        last_turn: tracker.last_turn.as_ref(),
        uncertain: tracker.offered().map(|waiting| waiting.text.as_str()),
        problem: problem.as_ref().map(|problem| (problem.kind, problem.past)),
        failure: problem
            .as_ref()
            .filter(|problem| problem.kind == ChatProblemKind::Failed)
            .and_then(|problem| problem.message.as_deref()),
        activity,
        opening: opening(activity, live.opening).is_some(),
        first_change: first_change.as_ref(),
        files_changed: tracker.files_changed(),
        last_response: tracker.last_response.as_deref(),
        stopped_sub_agents: tracker.stopped_sub_agents(),
        background_tasks: &tracker.background_tasks,
        handover: around.handover.as_deref().map(|handover| HandingOver {
            phase: handover.phase,
            waits: handover.waits.is_some(),
        }),
    });
    if status.rank == Rank::Idle
        && quota_ready(
            chat,
            tracker,
            problem.as_ref(),
            chrono::Utc::now().timestamp(),
        )
    {
        let quota = problem.get_or_insert_with(|| {
            let harness = tracker
                .last_turn
                .as_ref()
                .map_or(chat.harness.as_str(), |turn| {
                    tracker.turn_harness(turn, chat)
                });
            harness_problem(harness, ProblemKind::QuotaExhausted, None)
        });
        if quota.kind == ChatProblemKind::UsageLimit {
            status.rank = Rank::Blocked;
            status.word = "Usage limit reached".to_owned();
            status.label = status.word.clone();
            status.detail = None;
            status.attention_turn = tracker
                .last_turn
                .as_ref()
                .filter(|turn| {
                    matches!(
                        TurnEnding::of(turn),
                        Some(TurnEnding::Failed {
                            kind: ProblemKind::QuotaExhausted,
                            ..
                        })
                    )
                })
                .map(|turn| turn.id.clone());
        }
    }
    let interruption = match tracker.last_turn.as_ref().and_then(TurnEnding::of) {
        _ if activity != "interrupted" => None,
        _ if live.stop == Some(StopState::Unconfirmed) => Some("unconfirmed"),
        Some(TurnEnding::StoppedByPerson) => Some("stopped"),
        Some(TurnEnding::StoppedByTicketd(_)) => Some("quit"),
        _ => None,
    };
    let current_step = current_work(chat, tracker);
    let today_answer = tracker.last_turn.as_ref().and_then(|turn| {
        if chat.archived
            || chat.trashed
            || turn.position <= chat.attention_dismissed_through
            || !matches!(status.rank, Rank::Done | Rank::Idle)
            || !matches!(TurnEnding::of(turn), Some(TurnEnding::Completed))
        {
            return None;
        }
        Some(TodayAnswer {
            turn: turn.id.clone(),
            ended_at: turn.ended_at.clone()?,
            background_failed: tracker.background_tasks.iter().any(|task| {
                task.state == ticketd_core::BackgroundTaskState::Failed
                    && task
                        .ended_at
                        .as_ref()
                        .is_some_and(|at| at >= &turn.started_at)
            }),
        })
    });
    Summary {
        today_answer,
        id: chat.id.clone(),
        title: display_title(chat, around),
        harness_id: shown.to_owned(),
        harness_name: harness.to_owned(),
        // A managed folder is named by an id and never shared: the row leaves it out.
        folder_name: (!around.folder_missing && !chat.folder_managed)
            .then(|| last_component(&chat.execution_folder)),
        model: working.map_or_else(|| main_agent_model(live), |source| source.model.clone()),
        turn_running: chat.active_turn.is_some() && live.activity != Activity::Idle,
        tracked_main_turn: false,
        today_todo_id: None,
        planning: false,
        handoff_waits: status.rank == Rank::Question
            && around.handover.as_deref().is_some_and(|handover| {
                handover.waits.is_some() || handover.phase == HandoverPhase::Unknown
            }),
        first_ticket_title: around.links.iter().find_map(|link| match link {
            LinkedRecord::Ticket { title, .. } => Some(title.clone()),
            _ => None,
        }),
        started_agent_name: None,
        for_this_chat_only: false,
        turn_started_at: chat
            .active_turn
            .as_ref()
            .map(|turn| turn.started_at.clone()),
        continue_at: chat.continue_at.clone(),
        legacy_ticket_request: None,
        first_ticket: around.links.iter().find_map(|link| match link {
            LinkedRecord::Ticket { reference, .. } => Some(reference.clone()),
            LinkedRecord::Document { .. }
            | LinkedRecord::Project { .. }
            | LinkedRecord::Plan { .. } => None,
        }),
        project: around.project.clone(),
        tickets: around
            .links
            .iter()
            .filter_map(|link| match link {
                LinkedRecord::Ticket {
                    reference,
                    status,
                    project_status,
                    ..
                } => Some(TicketRef {
                    reference: reference.clone(),
                    status: status.clone(),
                    project_status: project_status.clone(),
                }),
                LinkedRecord::Document { .. }
                | LinkedRecord::Project { .. }
                | LinkedRecord::Plan { .. } => None,
            })
            .collect(),
        retention: retention(chat),
        activity,
        needs_you: status.rank.needs_you(),
        problem_past: problem.as_ref().is_some_and(|problem| problem.past),
        limit_resets_at: problem
            .as_ref()
            .filter(|problem| problem.kind == ChatProblemKind::UsageLimit)
            .and_then(|problem| problem.resets_at),
        problem: problem.map(|problem| problem.kind),
        interruption,
        first_change,
        preview: tracker
            .last_response
            .as_ref()
            .map(|text| text.chars().take(140).collect()),
        created_at: chat.created_at.clone(),
        updated_at: tracker
            .updated_at
            .clone()
            .unwrap_or(chat.created_at.clone()),
        status,
        current_step,
        muted: chat.muted,
        sub_agent: None,
        pinned: chat.pinned,
        quiet_tasks: attention::quiet_tasks(&tracker.background_tasks),
    }
}

/// Builds a Ticket-detail `Summary` row for one sub-agent linked to that Ticket,
/// carrying its parent Chat's metadata while reflecting the sub-agent's own state.
pub fn sub_agent_summary<'a>(
    parent: &Summary,
    live: &ChatLive,
    sub_agent: &ChatSubAgent,
    items: impl IntoIterator<Item = &'a ChatItem>,
) -> Option<Summary> {
    let latest = sub_agent.latest()?;
    let mut row = parent.clone();
    row.sub_agent = Some(LinkedSubAgentView {
        id: sub_agent.native_id.clone(),
        title: sub_agent.title(),
        status: status_word(latest.state),
    });
    row.turn_running = false;
    row.tracked_main_turn = false;
    row.legacy_ticket_request = None;
    row.interruption = None;
    row.problem = None;
    row.limit_resets_at = None;
    row.problem_past = false;
    row.status.unseen = false;
    row.status.detail = None;

    if latest.state == ChatSubAgentState::Running {
        let pending_kind = items.into_iter().find_map(|item| match item {
            ChatItem::Interaction(interaction)
                if interaction.state == ChatInteractionState::Pending
                    && matches!(
                        &interaction.owner,
                        ChatOwner::SubAgent { native_id } if native_id == &sub_agent.native_id
                    )
                    && live
                        .interactions
                        .iter()
                        .any(|asked| asked.interaction_id == interaction.id) =>
            {
                Some(interaction.kind)
            }
            _ => None,
        });
        match pending_kind {
            Some(ChatInteractionKind::Approval | ChatInteractionKind::ConnectorApproval) => {
                row.status.rank = Rank::Approval;
                row.status.word = "Approval needed".to_owned();
                row.status.label = "Approval needed".to_owned();
                row.needs_you = true;
                row.activity = "waiting";
            }
            Some(ChatInteractionKind::Question) => {
                row.status.rank = Rank::Question;
                row.status.word = "Question".to_owned();
                row.status.label = "Question".to_owned();
                row.needs_you = true;
                row.activity = "waiting";
            }
            None => {
                row.status.rank = Rank::Working;
                row.status.word = "Working".to_owned();
                row.status.label = "Working".to_owned();
                row.needs_you = false;
                row.activity = "working";
            }
        }
        if !latest.started_at.is_empty() && row.updated_at < latest.started_at {
            row.updated_at = latest.started_at.clone();
        }
    } else {
        let word = match latest.state {
            ChatSubAgentState::Completed => "Completed",
            ChatSubAgentState::Failed => "Failed",
            ChatSubAgentState::Stopped => "Stopped",
            ChatSubAgentState::Lost => "Contact lost",
            ChatSubAgentState::Running => unreachable!(),
        };
        row.status.rank = Rank::Idle;
        row.status.word = word.to_owned();
        row.status.label = word.to_owned();
        row.needs_you = false;
        row.activity = "idle";
        let at = latest
            .ended_at
            .as_deref()
            .filter(|at| !at.is_empty())
            .unwrap_or(latest.started_at.as_str());
        if !at.is_empty() {
            row.updated_at = at.to_owned();
        }
    }
    Some(row)
}

#[cfg(test)]
#[path = "chat_view_harness_tests.rs"]
mod harness_history_tests;

#[cfg(test)]
mod tests {
    use super::{
        BackgroundTaskState, BackgroundTaskStopper, Chat, ChatBackgroundTask, ChatInteraction,
        ChatInteractionKind, ChatInteractionState, ChatLive, ChatProblem, ChatProblemKind,
        ChatTool, ChatToolState, ChatTurn, ChatTurnState, Item, OlderSteps, Queued, Step,
        Surroundings, Tracker, background_task_stoppable, background_task_views, chat_state, items,
        opening, request, steps, summary,
    };
    use serde_json::json;
    use ticketd_chat_host::Activity;
    use ticketd_chat_host::attention;
    use ticketd_chat_host::{
        ApprovalDecision, ProblemKind, STOPPED_BY_TICKETD, StopReason, TurnEnding,
    };
    use ticketd_core::{BackgroundTaskKind, ChatSessionOrigin, TurnHarnesses};
    use ticketd_core::{ChatItem, ChatMessage, ChatOwner, ChatRole, ChatTurnStarter};

    #[test]
    fn delete_approval_exports_its_warning_alongside_the_comparison() {
        use ticketd_core::{
            connector_calls::{
                ConnectorApproval, ConnectorApprovalPreview, ConnectorChangePassage,
                ConnectorToolKey,
            },
            connector_setup::ToolKind,
        };

        let approval = super::ConnectorApprovalView::from(ConnectorApproval {
            call_id: uuid::Uuid::nil(),
            asker: "An agent".into(),
            service: "Fixture Service".into(),
            action: "delete a page".into(),
            tool_label: None,
            account: None,
            place: "Fixture page".into(),
            place_title: None,
            before: None,
            exact: r#"{"id":"page-1"}"#.into(),
            preview: Some(ConnectorApprovalPreview::Comparison {
                passages: vec![ConnectorChangePassage {
                    label: None,
                    before: "Existing page".into(),
                    after: String::new(),
                }],
            }),
            prior_uncertain: false,
            prior_uncertain_call: None,
            tool_review: Some(ConnectorToolKey {
                connector: "fixture".into(),
                tool: "delete_page".into(),
                revision: "fixture-review".into(),
                kind: ToolKind::Delete,
            }),
            always_allow: false,
        });
        let view = serde_json::to_value(approval).unwrap();
        assert_eq!(view["connector"], "fixture");
        assert_eq!(view["service"], "Fixture Service");
        assert_eq!(view["irreversible"], true);
        assert_eq!(view["preview"]["kind"], "comparison");
        assert_eq!(view["preview"]["passages"][0]["before"], "Existing page");
    }

    #[test]
    fn an_approval_view_carries_the_account_the_item_title_and_each_passages_label() {
        use ticketd_core::connector_calls::{
            ConnectorApproval, ConnectorApprovalPreview, ConnectorChangePassage,
        };

        let approval = |known: bool| ConnectorApproval {
            call_id: uuid::Uuid::nil(),
            asker: "An agent".into(),
            service: "Linear".into(),
            action: "change an issue’s status".into(),
            tool_label: None,
            account: known.then(|| "Casey Rivera".to_owned()),
            place: "MOR-121".into(),
            place_title: known.then(|| "Checkout brief".to_owned()),
            before: None,
            exact: r#"{"id":"MOR-121"}"#.into(),
            preview: Some(ConnectorApprovalPreview::Comparison {
                passages: vec![ConnectorChangePassage {
                    label: known.then(|| "Status".to_owned()),
                    before: "In progress".into(),
                    after: "Done".into(),
                }],
            }),
            prior_uncertain: false,
            prior_uncertain_call: None,
            tool_review: None,
            always_allow: false,
        };

        let known =
            serde_json::to_value(super::ConnectorApprovalView::from(approval(true))).unwrap();
        assert_eq!(known["account"], "Casey Rivera");
        assert_eq!(known["place"], "MOR-121");
        assert_eq!(known["place_title"], "Checkout brief");
        assert_eq!(known["preview"]["passages"][0]["label"], "Status");

        let unknown =
            serde_json::to_value(super::ConnectorApprovalView::from(approval(false))).unwrap();
        assert_eq!(unknown["place"], "MOR-121");
        assert!(unknown.get("account").is_none());
        assert!(unknown.get("place_title").is_none());
        assert!(unknown["preview"]["passages"][0].get("label").is_none());
    }

    /// U16, U21: work before the session's first turn runs is the session opening.
    #[test]
    fn work_before_the_sessions_first_turn_is_the_session_opening() {
        let resume = Some(ChatSessionOrigin::NativeResume);
        assert_eq!(opening("working", resume), Some("resume"));
        assert_eq!(
            opening("working", Some(ChatSessionOrigin::New)),
            Some("start")
        );
        assert_eq!(
            opening("working", Some(ChatSessionOrigin::FreshSession)),
            Some("start")
        );
        assert_eq!(opening("working", None), None);
        assert_eq!(opening("waiting", resume), None);
    }

    #[test]
    fn storage_failure_remains_visible_beside_uncertain_delivery() {
        let tracker = Tracker {
            uncertain: vec![super::Uncertain {
                id: "input".into(),
                position: 1,
                refused: None,
                text: String::new(),
            }],
            ..Tracker::default()
        };
        let live = ChatLive {
            saving: true,
            problem: Some(ChatProblem::StorageFailed {
                detail: "Could not write history".into(),
            }),
            ..ChatLive::idle()
        };
        let state = chat_state(&chat(None), &live, &tracker, &Surroundings::default());
        assert!(!state.saving_history);
        let delivery = state.problem.unwrap();
        assert_eq!(delivery.kind, ChatProblemKind::UncertainDelivery);
        assert_eq!(delivery.message_id.as_deref(), Some("input"));
        let storage = state.storage_problem.unwrap();
        assert_eq!(storage.kind, ChatProblemKind::Failed);
        assert!(storage.message.unwrap().contains("Could not write history"));
    }

    #[test]
    fn saved_interruptions_that_can_continue_offer_recovery() {
        for (ending, state, title) in [
            (
                TurnEnding::StoppedByTicketd(StopReason::Quit),
                ChatTurnState::Interrupted,
                Some("Stopped when ticketd quit"),
            ),
            (
                TurnEnding::ContactLost(None),
                ChatTurnState::Unknown,
                Some("Turn interrupted"),
            ),
            (
                TurnEnding::StoppedByTicketd(StopReason::Restore),
                ChatTurnState::Unknown,
                Some("Stopped when a backup was restored"),
            ),
            (
                TurnEnding::StoppedByTicketd(StopReason::StorageFailed),
                ChatTurnState::Unknown,
                Some("Stopped when Chat storage failed"),
            ),
            (
                TurnEnding::StoppedByTicketd(StopReason::TurnedOff),
                ChatTurnState::Interrupted,
                Some("Stopped when Chat was turned off"),
            ),
            (
                TurnEnding::StoppedByTicketd(StopReason::ExplicitResume),
                ChatTurnState::Interrupted,
                None,
            ),
            (
                TurnEnding::StoppedByPerson,
                ChatTurnState::Interrupted,
                None,
            ),
            (
                TurnEnding::Failed {
                    kind: ProblemKind::Other,
                    message: Some("Provider returned an error".to_owned()),
                    resets_at: None,
                },
                ChatTurnState::Failed,
                None,
            ),
        ] {
            let turn = ChatItem::Turn(ChatTurn {
                model: None,
                harness: "codex".to_owned(),
                id: "turn".to_owned(),
                position: 1,
                native_turn_id: None,
                state,
                detail: ending.detail(),
                problem: None,
                problem_resets_at: None,
                ending: Some(ending.key()),
                started_at: "2026-11-10T10:00:00Z".to_owned(),
                ended_at: Some("2026-11-10T10:00:40Z".to_owned()),
                origin: None,
                branch_point_id: None,
            });
            let tracker = Tracker::from_items(&[turn]);
            let chat = chat(None);
            let live = ChatLive::idle();
            let around = Surroundings::default();
            let opened = chat_state(&chat, &live, &tracker, &around);
            assert_eq!(
                opened
                    .problem
                    .as_ref()
                    .map(|problem| problem.title.as_str()),
                title
            );
            let checked = Surroundings {
                checked_turn: Some("turn".to_owned()),
                ..around
            };
            assert!(
                chat_state(&chat, &live, &tracker, &checked)
                    .problem
                    .is_none()
            );
        }
    }

    #[test]
    fn quota_attention_waits_for_the_reset_and_for_unscheduled_work() {
        let mut chat = chat(None);
        let tracker = Tracker::default();
        let mut problem = super::Problem {
            kind: ChatProblemKind::UsageLimit,
            resets_at: Some(100),
            ..super::Problem::default()
        };
        assert!(!super::quota_ready(&chat, &tracker, Some(&problem), 99));
        assert!(super::quota_ready(&chat, &tracker, Some(&problem), 100));
        problem.resets_at = None;
        assert!(super::quota_ready(&chat, &tracker, Some(&problem), 99));
        chat.continue_at = Some("2099-01-01T00:00:00Z".to_owned());
        assert!(!super::quota_ready(&chat, &tracker, Some(&problem), 100));
    }

    #[test]
    fn nothing_of_a_usage_limit_stays_once_the_chat_changed_hands() {
        let mut chat = chat(None);
        chat.harness = "claude-code".to_owned();
        let limited = ChatItem::Turn(ChatTurn {
            model: None,
            harness: "codex".to_owned(),
            id: "old".to_owned(),
            position: 1,
            native_turn_id: None,
            state: ChatTurnState::Failed,
            detail: None,
            problem: Some("quota_exhausted".to_owned()),
            problem_resets_at: Some(100),
            ending: Some(
                TurnEnding::Failed {
                    kind: ProblemKind::QuotaExhausted,
                    message: None,
                    resets_at: Some(100),
                }
                .key(),
            ),
            started_at: "2026-11-10T10:00:00Z".to_owned(),
            ended_at: Some("2026-11-10T10:00:40Z".to_owned()),
            origin: None,
            branch_point_id: None,
        });
        // Accepted by an acknowledgement alone: the message is there, its Turn is not.
        let side = |harness: &str| ticketd_core::HandoverSide {
            agent_id: None,
            agent_name: None,
            harness: harness.to_owned(),
        };
        let accepted = ChatItem::Message(ChatMessage {
            id: "m".to_owned(),
            position: 2,
            role: ChatRole::User,
            text: "Carry on.".to_owned(),
            attachments: Vec::new(),
            complete: true,
            turn_id: None,
            native_sub_agent_run_id: None,
            owner: ChatOwner::Main,
            queued: false,
            held: false,
            editing: false,
            requires_link_context: false,
            handover: Some(Box::new(ticketd_core::HandoverDivider {
                handover_id: "h".to_owned(),
                outcome: ticketd_core::HandoverOutcome::Accepted,
                at: "2026-11-10T10:05:00Z".to_owned(),
                from: side("codex"),
                to: side("claude-code"),
                sections: 0,
            })),
            note: None,
            attempts: Vec::new(),
            created_at: "2026-11-10T10:05:00Z".to_owned(),
        });
        let read = |tracker: &Tracker| {
            let around = Surroundings::default();
            let state = chat_state(&chat, &ChatLive::idle(), tracker, &around);
            let row = super::summary(&chat, &ChatLive::idle(), tracker, &around);
            (
                state.activity,
                state.problem.is_some(),
                row.problem.is_some(),
                row.limit_resets_at,
                row.needs_you,
            )
        };

        let mut tracker = Tracker::from_items(std::slice::from_ref(&limited));
        assert_eq!(read(&tracker), ("failed", true, true, Some(100), true));
        tracker.note(&accepted);
        assert_eq!(read(&tracker), ("idle", false, false, None, false));
        // A row reads the newest Turn by itself, after the history.
        tracker.note(&limited);
        assert_eq!(read(&tracker), ("idle", false, false, None, false));
    }

    fn chat(active_turn: Option<&str>) -> Chat {
        Chat {
            id: "c1".to_owned(),
            title: None,
            title_is_custom: false,
            harness: "codex".to_owned(),
            execution_folder: "/work/limiter".to_owned(),
            folder_managed: false,
            archived: false,
            trashed: false,
            queue_paused: false,
            codex_account: None,
            effective_settings: None,
            native_session_id: None,
            links: Vec::new(),
            active_turn: active_turn.map(|id| ChatTurn {
                model: None,
                harness: String::new(),
                id: id.to_owned(),
                position: 0,
                native_turn_id: None,
                state: ChatTurnState::Active,
                detail: None,
                problem: None,
                problem_resets_at: None,
                ending: None,
                started_at: String::new(),
                ended_at: None,
                origin: None,
                branch_point_id: None,
            }),
            seen_through: 0,
            attention_dismissed_through: 0,
            read_through: None,
            marked_unread: false,
            muted: false,
            pinned: false,
            restart_notice: Vec::new(),
            continue_at: None,
            continued_from_chat_id: None,
            continued_from_message_id: None,
            created_at: String::new(),
        }
    }

    #[test]
    fn a_prepared_edit_pauses_the_queue_after_held_messages() {
        let queued = |id: &str, editing| Queued {
            id: id.to_owned(),
            text: String::new(),
            editing,
            attachments: Vec::new(),
            refused_steer: None,
            from_design: false,
        };
        let around = Surroundings {
            queue: vec![queued("held", true), queued("prepared", false)],
            ..Surroundings::default()
        };
        let mut live = ChatLive::idle();
        let paused = |live: &ChatLive| {
            chat_state(&chat(None), live, &Tracker::default(), &around).queue_paused
        };
        assert!(!paused(&live));
        live.prepared_queue_edits.insert("prepared".to_owned());
        assert!(paused(&live));
    }

    fn tool(name: &str, input: &str, state: ChatToolState, output: Option<&str>) -> ChatTool {
        ChatTool {
            id: "t".to_owned(),
            position: 0,
            turn_id: Some("turn".to_owned()),
            owner: ChatOwner::Main,
            name: name.to_owned(),
            input: input.to_owned(),
            state,
            output: output.map(str::to_owned),
            output_truncated: false,
            started_at: None,
        }
    }

    #[test]
    fn a_chat_summary_selects_current_work_before_the_latest_step() {
        let chat = chat(Some("turn"));
        let live = ChatLive::idle();
        let around = Surroundings::default();
        let recorded = |state| {
            ChatItem::Tool(tool(
                "playwright.browser_click",
                r#"{"type":"mcpToolCall","arguments":{"element":"Pay €98.00"}}"#,
                state,
                None,
            ))
        };
        let plan = |status: &str| {
            ChatItem::Tool(ChatTool {
                id: "plan".to_owned(),
                ..tool(
                    ticketd_chat_host::records::PLAN_RECORD_NAME,
                    &json!({"steps":[{"text":"Verify checkout","status":status}]}).to_string(),
                    ChatToolState::Completed,
                    None,
                )
            })
        };
        let workers = [sub_agent_record(
            "worker",
            None,
            json!({}),
            vec![sub_agent_run("worker", 1, 1, ChatSubAgentState::Running)],
        )];
        let running = recorded(ChatToolState::Running);
        let done = recorded(ChatToolState::Completed);
        let checks = [
            (
                vec![running.clone(), plan("in_progress")],
                &workers[..],
                "Verify checkout",
            ),
            (
                vec![running, plan("completed")],
                &workers[..],
                "Clicking Pay €98.00",
            ),
            (vec![done.clone()], &workers[..], "1 sub-agent working"),
            (vec![done], &[][..], "Clicked Pay €98.00"),
        ];
        for (records, workers, expected) in checks {
            let tracker = Tracker::from_snapshot(&records, workers);
            assert_eq!(
                summary(&chat, &live, &tracker, &around)
                    .current_step
                    .as_deref(),
                Some(expected)
            );
        }
    }

    fn one(tool: &ChatTool) -> Step {
        let mut rows = steps(tool, "codex", &chat(None), Some("/Users/me"));
        assert_eq!(rows.len(), 1, "one row");
        rows.remove(0)
    }

    fn claude_chat(active_turn: Option<&str>) -> Chat {
        Chat {
            harness: "claude-code".to_owned(),
            ..chat(active_turn)
        }
    }

    fn claude_step(tool: &ChatTool) -> Step {
        let mut rows = steps(tool, "claude-code", &claude_chat(None), Some("/Users/me"));
        assert_eq!(rows.len(), 1, "one row");
        rows.remove(0)
    }

    fn codex_command(command: &str, status: &str, exit_code: i64) -> ChatTool {
        let input = json!({
            "type": "commandExecution",
            "command": format!("/bin/zsh -lc '{command}'"),
            "cwd": "/work/limiter",
            "status": status,
            "exitCode": exit_code,
            "durationMs": 600_000,
        });
        let state = match status {
            "completed" => ChatToolState::Completed,
            "declined" => ChatToolState::Declined,
            _ => ChatToolState::Failed,
        };
        tool(
            &format!("/bin/zsh -lc '{command}'"),
            &input.to_string(),
            state,
            None,
        )
    }

    fn texts(step: &Step) -> Vec<&str> {
        step.targets
            .iter()
            .map(|target| target.text.as_str())
            .collect()
    }

    #[test]
    fn a_codex_command_reads_as_what_it_did() {
        let read = one(&codex_command(
            "sed -n 1,120p /work/limiter/src/auth/limiter.ts",
            "completed",
            0,
        ));
        assert_eq!(
            (read.kind, texts(&read)),
            ("read", vec!["src/auth/limiter.ts"])
        );
        assert_eq!(read.targets[0].lines, Some([1, 120]));

        let ran = one(&codex_command(
            "cd apps/desktop && npm run typecheck",
            "completed",
            0,
        ));
        assert_eq!(
            (ran.kind, ran.command.as_deref(), ran.folder.as_deref()),
            ("run", Some("npm run typecheck"), Some("apps/desktop"))
        );
    }

    /// grep's exit 1 is a search that found nothing, not a failure.
    #[test]
    fn a_search_that_found_nothing_succeeded() {
        let search = one(&codex_command("rg -n legacyLimiter src", "failed", 1));
        assert_eq!(
            (search.kind, search.state, search.no_matches),
            ("search", "done", true)
        );
        let failed = one(&codex_command("npm run test:limiter", "failed", 1));
        assert_eq!(
            (failed.kind, failed.state, failed.exit_code),
            ("run", "failed", Some(1))
        );
        let timed_out = one(&codex_command("npm run test:e2e", "failed", 124));
        assert!(timed_out.timed_out);
    }

    #[test]
    fn a_declined_step_is_declined_also_in_records_stored_as_failed() {
        let declined = one(&codex_command("rm -rf node_modules", "declined", 0));
        assert_eq!((declined.kind, declined.state), ("delete", "declined"));
        let mut older = codex_command("rm -rf node_modules", "declined", 0);
        older.state = ChatToolState::Failed;
        assert_eq!(one(&older).state, "declined");
    }

    /// U4: a command that is waiting for approval, or was refused, is not told as run.
    #[test]
    fn a_step_says_whether_it_finished() {
        let states = [
            ChatToolState::Running,
            ChatToolState::Completed,
            ChatToolState::Failed,
            ChatToolState::Declined,
            ChatToolState::Unknown,
        ]
        .map(|state| {
            let tool = tool(
                "touch hello.txt",
                r#"{"type":"commandExecution"}"#,
                state,
                None,
            );
            steps(&tool, "codex", &chat(Some("turn")), None)[0].state
        });
        assert_eq!(states, ["running", "done", "failed", "declined", "unknown"]);
        // The turn ended before the step did.
        let left = tool(
            "npm run dev",
            r#"{"type":"commandExecution"}"#,
            ChatToolState::Running,
            None,
        );
        assert_eq!(one(&left).state, "not_finished");
    }

    #[test]
    fn a_codex_file_change_has_one_row_per_kind_of_change() {
        let input = json!({"type": "fileChange", "status": "completed", "changes": [
            {"path": "/work/limiter/src/a.ts", "kind": {"type": "update"}},
            {"path": "/work/limiter/src/b.ts", "kind": {"type": "add"}},
            {"path": "/work/limiter/src/c.ts", "kind": {"type": "update"}},
            {"path": "/work/limiter/old.ts", "kind": {"type": "delete"}},
        ]});
        let change = tool("Edit a", &input.to_string(), ChatToolState::Completed, None);
        let rows = steps(&change, "codex", &chat(None), None);
        assert_eq!(
            super::asked_to(&rows).map(|(_, _, subject)| subject),
            Some("edit src/a.ts, src/c.ts, edit src/b.ts, delete old.ts".to_owned())
        );
        let rows: Vec<_> = rows.iter().map(|row| (row.kind, texts(row))).collect();
        assert_eq!(
            rows,
            [
                ("edit", vec!["src/a.ts", "src/c.ts"]),
                ("create", vec!["src/b.ts"]),
                ("delete", vec!["old.ts"]),
            ]
        );
    }

    #[test]
    fn a_patch_approval_discloses_omitted_targets_including_unlisted_deletions() {
        use ticketd_chat_host::{ApprovalDecision, InteractionKind, LiveInteraction};

        let input = json!({"type": "fileChange", "changes": [
            {"path": "/work/limiter/src/a.ts", "kind": {"type": "update"},
             "ticketd_lines": {"added": 4, "removed": 1}},
        ], "ticketd_omitted_files": {"update": 2, "delete": 1}});
        let patch = ChatItem::Tool(tool(
            "Edit /work/limiter/src/a.ts, /work/limiter/b.ts, /work/limiter/c.ts, /work/limiter/old.ts",
            &input.to_string(),
            ChatToolState::Running,
            None,
        ));
        let approval = ChatItem::Interaction(ChatInteraction {
            id: "ask".to_owned(),
            position: 1,
            turn_id: Some("turn".to_owned()),
            owner: ChatOwner::Main,
            kind: ChatInteractionKind::Approval,
            native_request_id: None,
            prompt: "Apply file changes".to_owned(),
            reason: None,
            state: ChatInteractionState::Pending,
            response: None,
            tool_id: Some("t".to_owned()),
            asked_at: None,
            resolved_at: None,
        });
        let mut live = ChatLive::idle();
        live.interactions.push(LiveInteraction {
            interaction_id: "ask".to_owned(),
            kind: InteractionKind::approval(
                None,
                None,
                "Apply file changes",
                vec![ApprovalDecision::Deny],
            ),
        });
        let tracker = Tracker::from_items(&[patch, approval.clone()]);
        let Some(Item::Request { title, subject, .. }) =
            super::item(&approval, &chat(Some("turn")), &live, None, &tracker)
        else {
            panic!("expected an approval card");
        };
        assert_eq!(title, "Codex wants to");
        assert_eq!(
            subject.as_deref(),
            Some(
                "edit 3 files (2 paths omitted) including src/a.ts, delete 1 file (1 path omitted)"
            )
        );
    }

    #[test]
    fn a_file_step_carries_the_lines_its_harness_said_it_added_and_removed() {
        let input = json!({"type": "fileChange", "status": "completed", "changes": [
            {"path": "/work/limiter/src/a.ts", "kind": {"type": "update"},
             "diff": "--- a/src/a.ts\n+++ b/src/a.ts\n@@ -1,2 +1,3 @@\n-old\n+new\n+more\n same"},
            {"path": "/work/limiter/src/c.ts", "kind": {"type": "update"},
             "diff": "@@ -1 +1 @@\n-x\n+y"},
            {"path": "/work/limiter/src/b.ts", "kind": {"type": "add"}, "diff": "one\ntwo"},
            {"path": "/work/limiter/src/d.ts", "kind": {"type": "update"}},
        ]});
        let change = tool("Edit a", &input.to_string(), ChatToolState::Completed, None);
        let counts: Vec<_> = steps(&change, "codex", &chat(None), None)
            .iter()
            .map(|row| (row.kind, row.added_lines, row.removed_lines))
            .collect();
        // One change without a diff leaves its row's count untold.
        assert_eq!(counts, [("edit", None, None), ("create", Some(2), Some(0))]);

        // Claude Code says it in the tool's result, which the adapter keeps.
        let edit = claude_step(&tool(
            "Edit",
            r#"{"file_path":"/work/limiter/src/a.ts","ticketd_lines":{"added":48,"removed":6}}"#,
            ChatToolState::Completed,
            None,
        ));
        assert_eq!((edit.added_lines, edit.removed_lines), (Some(48), Some(6)));
        let untold = claude_step(&tool(
            "Edit",
            r#"{"file_path":"/work/limiter/src/a.ts"}"#,
            ChatToolState::Completed,
            None,
        ));
        assert_eq!(untold.added_lines, None);
    }

    /// A Claude Code command's own description reaches the view; one without it, and
    /// every other tool, carries none, and serializes without the field.
    #[test]
    fn a_commands_description_reaches_the_step() {
        let done = ChatToolState::Completed;
        let described = claude_step(&tool(
            "Bash",
            r#"{"command":"npm test","description":"Run the unit tests"}"#,
            done,
            None,
        ));
        assert_eq!(described.description.as_deref(), Some("Run the unit tests"));
        assert_eq!(described.command.as_deref(), Some("npm test"));
        assert_eq!(
            serde_json::to_value(&described).expect("a step serializes")["description"],
            "Run the unit tests"
        );
        let plain = claude_step(&tool("Bash", r#"{"command":"npm test"}"#, done, None));
        assert_eq!(plain.description, None);
        assert!(
            serde_json::to_value(&plain)
                .expect("a step serializes")
                .get("description")
                .is_none(),
            "an older record still parses without it"
        );
    }

    #[test]
    fn a_connector_step_uses_the_saved_call_across_harnesses() {
        use ticketd_core::connector_calls::{CallStep, DEVELOPMENT_CONNECTOR, STEP_RECORD};

        let input = serde_json::to_string(&CallStep {
            blocked: false,
            connector: DEVELOPMENT_CONNECTOR.into(),
            tool: "read_note".into(),
            target: "“Launch checklist”".into(),
            why: None,
            recovery: None,
            limit: None,
        })
        .expect("the call record serializes");
        let mut observed = tool(STEP_RECORD, &input, ChatToolState::Completed, None);
        observed.id = "ticketd:connector:f4beea9b-038b-4cd0-a3b6-3591f68b0001".into();

        for harness in ["claude-code", "codex", "antigravity"] {
            let mut chat_record = chat(None);
            chat_record.harness = harness.to_owned();
            let steps = steps(&observed, harness, &chat_record, None);
            let [step] = steps.as_slice() else {
                panic!("expected one connector step for {harness}");
            };
            assert_eq!(step.state, "done");
            assert_eq!(step.target, "“Launch checklist”");
            assert!(step.command.is_none() && step.output.is_none());
            let call = &step.ticketd.as_ref().expect("connector sentence")[0];
            assert_eq!(call.verb, "read");
            assert_eq!(call.connector.as_deref(), Some(DEVELOPMENT_CONNECTOR));
            assert_eq!(
                call.words
                    .iter()
                    .map(|word| word.text.as_str())
                    .collect::<Vec<_>>(),
                ["“Launch checklist”", "in", "Development"],
            );
        }
    }

    #[test]
    fn codex_step_pictures_project_only_safe_metadata() {
        let id = "00000000-0000-4000-8000-000000000001";
        let input = json!({
            "type": "imageView",
            "ticketd_step_pictures": [{
                "id": id,
                "kind": "opened_image",
                "width": null,
                "height": null,
                "source": "unverified_file"
            }]
        });
        let tool = tool(
            "View image",
            &input.to_string(),
            ChatToolState::Completed,
            None,
        );
        let projected = steps(&tool, "codex", &chat(None), None);
        let projected = serde_json::to_value(&projected[0]).unwrap();
        assert_eq!(projected["pictures"], input["ticketd_step_pictures"]);
        assert_eq!(projected["kind"], "other");
        assert_eq!(projected["targets"][0]["text"], "View image");
    }

    #[test]
    fn terminal_read_and_list_steps_render_across_claude_codex_and_antigravity() {
        let bin = "/Users/me/ticketd/target/debug/ticketd";
        let list_cmd = format!("{bin} terminal list");
        let read_cmd = format!("{bin} terminal read term-9 --offset 0 --limit 200");
        let list_output = r#"[{"id":"term-9","title":"npm run dev","shell_name":"zsh","folder":"/work/limiter","status":{"kind":"running"},"owner":{"kind":"chat","id":"c1"}}]"#;
        let read_output = r#"{"terminal_id":"term-9","title":"npm run dev","owner":{"kind":"chat","id":"c1"},"status":{"kind":"running"},"lines":["VITE v8 ready on :5173"],"offset":0,"next_offset":1,"total_lines":1,"truncated":false,"has_more":false}"#;

        let harness_cases: [(&str, &str, String, String); 3] = [
            (
                "claude-code",
                "Bash",
                json!({ "command": list_cmd }).to_string(),
                json!({ "command": read_cmd }).to_string(),
            ),
            (
                "codex",
                "commandExecution",
                json!({ "type": "commandExecution", "command": list_cmd, "cwd": "/work/limiter", "exitCode": 0 }).to_string(),
                json!({ "type": "commandExecution", "command": read_cmd, "cwd": "/work/limiter", "exitCode": 0 }).to_string(),
            ),
            (
                "antigravity",
                "run_command",
                json!({
                    "toolCallId": "call-list",
                    "title": "Run command",
                    "kind": "execute",
                    "status": "completed",
                    "rawInput": { "CommandLine": list_cmd, "Cwd": "/work/limiter" },
                    "rawOutput": { "exit_code": 0 }
                })
                .to_string(),
                json!({
                    "toolCallId": "call-read",
                    "title": "Run command",
                    "kind": "execute",
                    "status": "completed",
                    "rawInput": { "CommandLine": read_cmd, "Cwd": "/work/limiter" },
                    "rawOutput": { "exit_code": 0 }
                })
                .to_string(),
            ),
        ];

        for (harness, tool_name, list_input, read_input) in harness_cases {
            let mut chat_record = chat(None);
            chat_record.harness = harness.to_owned();

            let list_steps = steps(
                &tool(
                    tool_name,
                    &list_input,
                    ChatToolState::Completed,
                    Some(list_output),
                ),
                harness,
                &chat_record,
                None,
            );
            assert_eq!(list_steps.len(), 1, "{harness} list");
            let list_step = &list_steps[0];
            assert_eq!(list_step.kind, "run");
            assert_eq!(list_step.target, "ticketd terminal list");
            assert_eq!(list_step.command.as_deref(), Some(list_cmd.as_str()));
            assert_eq!(list_step.output.as_deref(), Some(list_output));
            let list_calls = list_step.ticketd.as_ref().expect("list ticketd sentence");
            assert_eq!(list_calls[0].verb, "list");
            assert_eq!(list_calls[0].words[0].text, "terminals");

            let read_steps = steps(
                &tool(
                    tool_name,
                    &read_input,
                    ChatToolState::Completed,
                    Some(read_output),
                ),
                harness,
                &chat_record,
                None,
            );
            assert_eq!(read_steps.len(), 1, "{harness} read");
            let read_step = &read_steps[0];
            assert_eq!(read_step.kind, "run");
            assert_eq!(
                read_step.target,
                "ticketd terminal read term-9 --offset 0 --limit 200"
            );
            assert_eq!(read_step.command.as_deref(), Some(read_cmd.as_str()));
            assert!(
                read_step
                    .output
                    .as_deref()
                    .is_some_and(|out| out.contains("VITE v8 ready on :5173")),
                "{harness}: expandable Step must carry the output read"
            );
            let read_calls = read_step.ticketd.as_ref().expect("read ticketd sentence");
            assert_eq!(read_calls[0].verb, "read");
            assert_eq!(read_calls[0].words[0].text, "the terminal");
            assert_eq!(read_calls[0].words[1].text, "npm run dev");
            assert!(read_calls[0].words[1].code);

            // While running with no output yet, the Step falls back to the terminal ID.
            let running_steps = steps(
                &tool(tool_name, &read_input, ChatToolState::Running, None),
                harness,
                &chat_record,
                None,
            );
            let running_calls = running_steps[0].ticketd.as_ref().expect("running sentence");
            assert_eq!(running_calls[0].verb, "read");
            assert_eq!(running_calls[0].words[1].text, "term-9");
        }
    }

    #[test]
    fn claude_code_tools_read_as_their_kind() {
        let done = ChatToolState::Completed;
        let row = |name: &str, input: &str, output: Option<&str>| {
            let step = claude_step(&tool(name, input, done, output));
            (step.kind, step.variant, texts(&step).join(", "))
        };
        let ran = claude_step(&tool(
            "PowerShell",
            r#"{"command":"ticketd --version"}"#,
            done,
            None,
        ));
        assert_eq!(
            (ran.kind, ran.command.as_deref()),
            ("run", Some("ticketd --version"))
        );
        assert_eq!(
            row("Bash", r#"{"command":"rm -f /Users/me/notes.txt"}"#, None),
            ("delete", None, "~/notes.txt".to_owned())
        );
        let read = claude_step(&tool(
            "Read",
            r#"{"file_path":"/work/limiter/src/a.ts","offset":40,"limit":51}"#,
            done,
            None,
        ));
        assert_eq!((read.kind, texts(&read)), ("read", vec!["src/a.ts"]));
        assert_eq!(read.targets[0].lines, Some([40, 90]));
        let grep = claude_step(&tool(
            "Grep",
            r#"{"pattern":"RateLimiter","path":"/work/limiter/src"}"#,
            done,
            Some("No files found"),
        ));
        assert_eq!(
            (grep.kind, grep.targets[0].scope.as_deref(), grep.no_matches),
            ("search", Some("src"), true)
        );
        let input = r#"{"file_path":"/work/limiter/src/new.ts","content":"x"}"#;
        assert_eq!(
            row(
                "Write",
                input,
                Some("File created successfully at: /work/limiter/src/new.ts")
            ),
            ("create", None, "src/new.ts".to_owned())
        );
        assert_eq!(
            row(
                "Write",
                input,
                Some("The file /work/limiter/src/new.ts has been updated successfully.")
            ),
            ("edit", None, "src/new.ts".to_owned())
        );
        assert_eq!(
            row(
                "WebFetch",
                r#"{"url":"https://docs.rs/serde/latest/?q=1"}"#,
                None
            ),
            ("web", Some("fetch"), "docs.rs/serde/latest".to_owned())
        );
        assert_eq!(
            row("WebSearch", r#"{"query":"tauri updater"}"#, None),
            ("web", None, "tauri updater".to_owned())
        );
        assert_eq!(
            row("mcp__linear__get_issue", "{}", None),
            ("other", None, "mcp__linear__get_issue".to_owned())
        );
    }

    /// LIVE-4: a ticketd call reads as a sentence; the exact command stays behind it,
    /// and so does the approval asked for it. Claude Code's plan file is "its plan".
    #[test]
    fn ticketd_calls_and_plan_files_read_as_what_they_do() {
        let bin = "/Users/me/ticketd/target/debug/ticketd";
        let script = format!("T={bin}\n$T change T-MP4 --status \"In progress\"");
        let input = json!({ "command": script }).to_string();
        let step = claude_step(&tool("Bash", &input, ChatToolState::Completed, None));
        assert_eq!(step.kind, "run");
        assert_eq!(
            step.target,
            r#"ticketd change T-MP4 --status "In progress""#
        );
        assert_eq!(step.command.as_deref(), Some(script.as_str()));
        let calls = step.ticketd.clone().expect("told as a sentence");
        assert_eq!(calls[0].verb, "set");

        // An unknown call says its words, without the path.
        let input = json!({ "command": format!("{bin} skills install --harness codex") });
        let other = claude_step(&tool(
            "Bash",
            &input.to_string(),
            ChatToolState::Completed,
            None,
        ));
        assert_eq!(other.ticketd.expect("said")[0].verb, "run");
        assert_eq!(other.target, "ticketd skills install --harness codex");

        // LIVE2-1: a compound of ticketd calls is one sentence per call.
        let compound = format!(
            "T={bin}; $T skills get chat | head -80; echo ----; $T show T-MP3 2>&1 || $T --help"
        );
        let input = json!({ "command": compound });
        let calls = claude_step(&tool(
            "Bash",
            &input.to_string(),
            ChatToolState::Completed,
            None,
        ))
        .ticketd
        .expect("said");
        assert_eq!(
            calls.iter().map(|call| call.verb).collect::<Vec<_>>(),
            ["read", "read", "read"]
        );

        // Anything else stays the command, with ticketd's path left out of it.
        let input = json!({ "command": format!("{bin} export | sh") });
        let raw = claude_step(&tool(
            "Bash",
            &input.to_string(),
            ChatToolState::Completed,
            None,
        ));
        assert_eq!(raw.ticketd, None);
        assert_eq!(raw.target, "ticketd export | sh");
        assert_eq!(
            raw.command.as_deref(),
            Some(format!("{bin} export | sh").as_str())
        );
        let (_, _, subject) = super::asked_to(&[raw]).expect("asked");
        assert_eq!(subject, "ticketd export | sh");

        let interaction = ChatInteraction {
            id: "ask".to_owned(),
            position: 0,
            turn_id: Some("turn".to_owned()),
            owner: ChatOwner::Main,
            kind: ChatInteractionKind::Approval,
            native_request_id: None,
            prompt: script.clone(),
            reason: None,
            state: ChatInteractionState::Answered,
            response: Some("allow".to_owned()),
            tool_id: Some("t".to_owned()),
            asked_at: Some("2026-11-13T10:00:00Z".to_owned()),
            resolved_at: Some("2026-11-13T10:02:00Z".to_owned()),
        };
        let Item::Request {
            title,
            subject,
            command,
            ticketd,
            at,
            resolved_at,
            ..
        } = request(
            &interaction,
            &ChatLive::idle(),
            "Claude Code",
            std::slice::from_ref(&step),
        )
        else {
            panic!("a request");
        };
        assert_eq!(title, "Claude Code asked to");
        assert_eq!(subject.as_deref(), Some(step.target.as_str()));
        assert_eq!(command.as_deref(), Some(script.as_str()));
        assert!(ticketd.is_some());
        assert_eq!(at, "2026-11-13T10:00:00Z");
        assert_eq!(resolved_at.as_deref(), Some("2026-11-13T10:02:00Z"));

        let plan = json!({ "file_path": "/Users/me/.claude/plans/quiet-otter.md" });
        let wrote = claude_step(&tool(
            "Write",
            &plan.to_string(),
            ChatToolState::Completed,
            None,
        ));
        assert_eq!(wrote.variant, Some("plan"));
        assert!(wrote.targets.is_empty());
    }

    /// U4: the card shows what would run apart from why the harness asks.
    #[test]
    fn an_approval_shows_its_command_apart_from_its_reason() {
        let interaction = ChatInteraction {
            id: "ask-1".to_owned(),
            position: 0,
            turn_id: Some("turn".to_owned()),
            owner: ChatOwner::Main,
            kind: ChatInteractionKind::Approval,
            native_request_id: Some("0".to_owned()),
            prompt: "touch hello.txt".to_owned(),
            reason: Some("Allow creating hello.txt?".to_owned()),
            state: ChatInteractionState::Answered,
            response: Some("deny".to_owned()),
            tool_id: None,
            asked_at: None,
            resolved_at: None,
        };
        let Item::Request {
            subject, reason, ..
        } = request(&interaction, &ChatLive::idle(), "Codex", &[])
        else {
            panic!("an interaction is a request");
        };
        assert_eq!(subject.as_deref(), Some("touch hello.txt"));
        assert_eq!(reason.as_deref(), Some("Allow creating hello.txt?"));

        // Asked for a step, the title says what the step would do, subject inline.
        let title = |step: &Step| match request(
            &interaction,
            &ChatLive::idle(),
            "Codex",
            std::slice::from_ref(step),
        ) {
            Item::Request { title, subject, .. } => (title, subject),
            other => panic!("a request, got {other:?}"),
        };
        let run = one(&codex_command(
            "npm install @pagerduty/pdjs",
            "inProgress",
            0,
        ));
        assert_eq!(
            title(&run),
            (
                "Codex asked to run".to_owned(),
                Some("npm install @pagerduty/pdjs".to_owned())
            )
        );
        let edit = one(&tool("Edit src/a.ts", "", ChatToolState::Running, None));
        assert_eq!(
            title(&edit),
            (
                "Codex asked to edit".to_owned(),
                Some("src/a.ts".to_owned())
            )
        );
        let read = one(&codex_command("cat src/a.ts", "inProgress", 0));
        assert_eq!(
            title(&read),
            (
                "Codex asked to read".to_owned(),
                Some("src/a.ts".to_owned())
            )
        );
    }

    #[test]
    fn a_saved_claude_edit_uses_the_same_path_in_history_and_approval() {
        use super::{Tracker, item};
        use ticketd_core::ChatItem;

        let chat = claude_chat(None);
        let record = ChatItem::Tool(tool(
            "Edit",
            r#"{"file_path":"/work/limiter/src/auth/config.ts"}"#,
            ChatToolState::Completed,
            Some("The file was updated successfully."),
        ));
        let approval = ChatItem::Interaction(ChatInteraction {
            id: "ask".to_owned(),
            position: 0,
            turn_id: Some("turn".to_owned()),
            owner: ChatOwner::Main,
            kind: ChatInteractionKind::Approval,
            native_request_id: None,
            prompt: "Permission to change the configuration".to_owned(),
            reason: None,
            state: ChatInteractionState::Answered,
            response: Some("allow".to_owned()),
            tool_id: Some("t".to_owned()),
            asked_at: None,
            resolved_at: None,
        });
        let tracker = Tracker::from_items(&[record.clone(), approval.clone()]);
        let live = ChatLive::idle();
        let Some(Item::Steps { steps, .. }) = item(&record, &chat, &live, None, &tracker) else {
            panic!("a step");
        };
        assert_eq!(steps[0].kind, "edit");
        assert_eq!(texts(&steps[0]), ["src/auth/config.ts"]);
        assert_eq!(
            steps[0].output.as_deref(),
            Some("The file was updated successfully.")
        );
        let Some(Item::Request { title, subject, .. }) =
            item(&approval, &chat, &live, None, &tracker)
        else {
            panic!("an approval");
        };
        assert_eq!(title, "Claude Code asked to edit");
        assert_eq!(subject.as_deref(), Some("src/auth/config.ts"));
    }

    #[test]
    fn a_saved_antigravity_edit_shows_its_file_in_history_and_approval() {
        use super::{Tracker, item};

        let chat = Chat {
            harness: "antigravity".to_owned(),
            ..chat(None)
        };
        let approval = ChatItem::Interaction(ChatInteraction {
            id: "ask".to_owned(),
            position: 0,
            turn_id: Some("turn".to_owned()),
            owner: ChatOwner::Main,
            kind: ChatInteractionKind::Approval,
            native_request_id: None,
            prompt: "Permission to edit the file".to_owned(),
            reason: None,
            state: ChatInteractionState::Answered,
            response: Some("allow".to_owned()),
            tool_id: Some("t".to_owned()),
            asked_at: None,
            resolved_at: None,
        });
        let live = ChatLive::idle();

        for (location, input_path, expected) in [
            (
                Some("/work/limiter/src/location.rs"),
                Some("/work/limiter/src/input.rs"),
                "src/location.rs",
            ),
            (None, Some("/work/limiter/src/input.rs"), "src/input.rs"),
            (None, None, "src/diff.rs"),
        ] {
            let mut evidence = json!({
                "toolCallId": "t",
                "title": "Edit file",
                "kind": "edit",
                "status": "completed",
                "content": [{
                    "type": "diff",
                    "path": "/work/limiter/src/diff.rs",
                    "oldText": "old\n",
                    "newText": "new\n"
                }]
            });
            if let Some(path) = location {
                evidence["locations"] = json!([{ "path": path }]);
            }
            if let Some(path) = input_path {
                evidence["rawInput"] = json!({ "TargetFile": path });
            }
            let record = ChatItem::Tool(tool(
                "Edit file",
                &evidence.to_string(),
                ChatToolState::Completed,
                None,
            ));
            let tracker = Tracker::from_items(&[record.clone(), approval.clone()]);
            let Some(Item::Steps { steps, .. }) = item(&record, &chat, &live, None, &tracker)
            else {
                panic!("a step");
            };
            let Some(Item::Request { title, subject, .. }) =
                item(&approval, &chat, &live, None, &tracker)
            else {
                panic!("an approval");
            };
            assert_eq!(steps[0].kind, "edit");
            assert_eq!(title, "Antigravity asked to edit");
            assert_eq!(
                (texts(&steps[0]), subject.as_deref()),
                (vec![expected], Some(expected))
            );
        }
    }

    #[test]
    fn a_saved_antigravity_move_shows_both_paths_in_history_and_approval() {
        use super::{Tracker, item};

        let chat = Chat {
            harness: "antigravity".to_owned(),
            ..chat(None)
        };
        let approval = ChatItem::Interaction(ChatInteraction {
            id: "ask".to_owned(),
            position: 0,
            turn_id: Some("turn".to_owned()),
            owner: ChatOwner::Main,
            kind: ChatInteractionKind::Approval,
            native_request_id: None,
            prompt: "Permission to move files".to_owned(),
            reason: None,
            state: ChatInteractionState::Answered,
            response: Some("allow".to_owned()),
            tool_id: Some("t".to_owned()),
            asked_at: None,
            resolved_at: None,
        });
        let live = ChatLive::idle();
        let source = "/work/limiter/src/old.rs";
        let destination = "/work/limiter/src/new.rs";
        let both = ["src/old.rs", "src/new.rs"];

        for (raw_input, locations, expected) in [
            (
                json!({"SourcePath": source, "DestinationPath": destination}),
                json!([{"path": source}]),
                both.as_slice(),
            ),
            (
                json!({"SourcePath": source}),
                json!([{"path": destination}]),
                both.as_slice(),
            ),
            (
                json!({"DestinationPath": destination}),
                json!([]),
                &["src/new.rs"],
            ),
            (
                serde_json::Value::Null,
                json!([{"path": source}, {"path": destination}, {"path": source}]),
                both.as_slice(),
            ),
            (
                json!({"TargetFile": destination}),
                json!([]),
                &["src/new.rs"],
            ),
        ] {
            let evidence = json!({
                "toolCallId": "t", "title": "Move file", "kind": "move",
                "status": "completed", "rawInput": raw_input, "locations": locations,
            });
            let record = ChatItem::Tool(tool(
                "Move file",
                &evidence.to_string(),
                ChatToolState::Completed,
                None,
            ));
            let tracker = Tracker::from_items(&[record.clone(), approval.clone()]);
            let Some(Item::Steps { steps, .. }) = item(&record, &chat, &live, None, &tracker)
            else {
                panic!("a step");
            };
            let Some(Item::Request { title, subject, .. }) =
                item(&approval, &chat, &live, None, &tracker)
            else {
                panic!("an approval");
            };
            assert_eq!(steps[0].kind, "edit");
            assert_eq!(title, "Antigravity asked to edit");
            assert_eq!(texts(&steps[0]), expected, "{evidence}");
            assert_eq!(subject, Some(expected.join(", ")), "{evidence}");
        }
    }

    #[test]
    fn a_live_native_approval_serializes_only_provider_supplied_scopes_and_warnings() {
        use super::item;
        use ticketd_chat_host::{
            ApprovalOption, ApprovalOptionKind, InteractionKind, LiveInteraction,
        };

        let reason = "Review the command.";
        let approval = ChatItem::Interaction(
            serde_json::from_value(json!({
                "id": "ask",
                "position": 1,
                "turn_id": "turn",
                "kind": "approval",
                "prompt": "Print a fixture",
                "reason": reason,
                "state": "pending"
            }))
            .unwrap(),
        );
        let chat = Chat {
            harness: "antigravity".to_owned(),
            ..chat(Some("turn"))
        };
        let mut live = ChatLive::idle();
        live.interactions.push(LiveInteraction {
            interaction_id: "ask".to_owned(),
            kind: InteractionKind::NativeApproval {
                description: "Print a fixture".to_owned(),
                reason: Some(reason.to_owned()),
                proposed_edits: None,
                options: vec![
                    ApprovalOption {
                        id: "allow".to_owned(),
                        label: "Allow once".to_owned(),
                        warning: None,
                        kind: None,
                    },
                    ApprovalOption {
                        id: "provider-option-7".to_owned(),
                        label: "Allow always".to_owned(),
                        warning: Some("Adds a persistent rule.".to_owned()),
                        kind: Some(ApprovalOptionKind::AllowAlways),
                    },
                    ApprovalOption {
                        id: "option-37".to_owned(),
                        label: "Run it this time".to_owned(),
                        warning: None,
                        kind: Some(ApprovalOptionKind::AllowOnce),
                    },
                    ApprovalOption {
                        id: "option-67".to_owned(),
                        label: "Skip".to_owned(),
                        warning: None,
                        kind: Some(ApprovalOptionKind::RejectOnce),
                    },
                    ApprovalOption {
                        id: "option-93".to_owned(),
                        label: "Skip every time".to_owned(),
                        warning: None,
                        kind: Some(ApprovalOptionKind::RejectAlways),
                    },
                ],
            },
        });
        let tracker = Tracker::from_items(std::slice::from_ref(&approval));
        let view = item(&approval, &chat, &live, None, &tracker).unwrap();
        let json = serde_json::to_value(view).unwrap();
        assert_eq!(json["reason"], reason);
        assert!(json.get("proposed_edits").is_none());
        assert_eq!(
            json["options"],
            json!([
                {"id": "allow", "label": "Allow once"},
                {"id": "provider-option-7", "label": "Allow always", "warning": "Adds a persistent rule.", "approval_scope": "allow_always"},
                {"id": "option-37", "label": "Run it this time", "approval_scope": "allow_once"},
                {"id": "option-67", "label": "Skip", "approval_scope": "deny_once"},
                {"id": "option-93", "label": "Skip every time", "approval_scope": "deny_always"},
            ])
        );
        let InteractionKind::NativeApproval { proposed_edits, .. } = &mut live.interactions[0].kind
        else {
            panic!("a native approval");
        };
        *proposed_edits = Some(
            ticketd_core::recorded_diffs(
                "sample.txt",
                &[ticketd_core::ChatPatch::Added("new contents".to_owned())],
            )
            .0,
        );
        let view = item(&approval, &chat, &live, None, &tracker).unwrap();
        let json = serde_json::to_value(view).unwrap();
        assert_eq!(json["proposed_edits"][0]["path"], "sample.txt");
    }

    #[test]
    fn a_saved_antigravity_create_retains_its_target_after_preview_compaction() {
        use super::{Tracker, item};

        let chat = Chat {
            harness: "antigravity".to_owned(),
            ..chat(None)
        };
        let record = ChatItem::Tool(tool(
            "Write files",
            r#"{"toolCallId":"t","title":"","kind":"edit","status":"completed","rawInput":{"TargetFile":"/work/limiter/src/generated.rs","_ticketdAllFilesAdded":true,"_ticketdAddedLines":64}}"#,
            ChatToolState::Completed,
            None,
        ));
        let approval = ChatItem::Interaction(ChatInteraction {
            id: "ask".to_owned(),
            position: 0,
            turn_id: Some("turn".to_owned()),
            owner: ChatOwner::Main,
            kind: ChatInteractionKind::Approval,
            native_request_id: None,
            prompt: "Permission to write files".to_owned(),
            reason: None,
            state: ChatInteractionState::Answered,
            response: Some("allow".to_owned()),
            tool_id: Some("t".to_owned()),
            asked_at: None,
            resolved_at: None,
        });
        let tracker = Tracker::from_items(&[record.clone(), approval.clone()]);
        let live = ChatLive::idle();
        let Some(Item::Steps { steps, .. }) = item(&record, &chat, &live, None, &tracker) else {
            panic!("a step");
        };
        let Some(Item::Request { subject, .. }) = item(&approval, &chat, &live, None, &tracker)
        else {
            panic!("an approval");
        };
        assert_eq!(steps[0].kind, "create");
        assert_eq!(steps[0].added_lines, Some(64));
        assert_eq!(texts(&steps[0]), ["src/generated.rs"]);
        assert_eq!(subject.as_deref(), Some("src/generated.rs"));
    }

    /// #367: a turn's records read by whether it still runs, and a stop that did not
    /// confirm leaves the plan unconfirmed rather than finished.
    #[test]
    fn turn_records_read_by_whether_their_turn_runs() {
        use super::{Tracker, item};
        use ticketd_chat_host::StopState;
        use ticketd_chat_host::records::{
            FILES_RECORD_NAME, PLAN_RECORD_NAME, REASONING_RECORD_NAME,
        };
        use ticketd_core::ChatItem;
        let record = |name: &str, input: &str, state| {
            ChatItem::Tool(ChatTool {
                id: name.to_owned(),
                turn_id: Some("turn-1".to_owned()),
                owner: ChatOwner::Main,
                ..tool(name, input, state, None)
            })
        };
        let plan = record(
            PLAN_RECORD_NAME,
            r#"{"steps":[{"text":"Add it","status":"in_progress","active_label":null}],"explanation":null}"#,
            ChatToolState::Completed,
        );
        let mut stopping = ChatLive::idle();
        stopping.stop = Some(StopState::Unconfirmed);
        let state = |chat: &Chat, live: &_| match item(&plan, chat, live, None, &Tracker::default())
        {
            Some(Item::Plan { state, .. }) => state,
            other => panic!("a plan, got {other:?}"),
        };
        let running = ChatLive::idle();
        assert_eq!(state(&chat(Some("turn-1")), &running), "running");
        assert_eq!(state(&chat(Some("turn-1")), &stopping), "unconfirmed");
        assert_eq!(state(&chat(None), &running), "ended");

        let thinking = record(
            REASONING_RECORD_NAME,
            r#"{"running":true,"started_at":1,"ended_at":null,"text":null,"heading":null}"#,
            ChatToolState::Running,
        );
        let Some(Item::Reasoning { state, .. }) = item(
            &thinking,
            &chat(None),
            &ChatLive::idle(),
            None,
            &Tracker::default(),
        ) else {
            panic!("reasoning");
        };
        assert_eq!(state, "not_finished");

        let files = record(
            FILES_RECORD_NAME,
            r#"{"files":[{"path":"src/limiter.ts","kind":"added","from":null,"added_lines":48,"removed_lines":0,"confirmed":true}]}"#,
            ChatToolState::Completed,
        );
        let Some(Item::Files { files: shown, .. }) = item(
            &files,
            &chat(None),
            &ChatLive::idle(),
            None,
            &Tracker::default(),
        ) else {
            panic!("files");
        };
        assert_eq!(shown[0].path, "src/limiter.ts");
        assert_eq!(shown[0].open_path, "/work/limiter/src/limiter.ts");

        // When the turn ends, its records are shown again with the turn.
        let tracker = Tracker::from_items(&[plan.clone(), files]);
        assert_eq!(tracker.dependents().len(), 2);
    }

    #[test]
    fn an_answered_question_keeps_its_answer_for_the_receipt() {
        let interaction = ChatInteraction {
            id: "ask-2".to_owned(),
            position: 0,
            turn_id: Some("turn".to_owned()),
            owner: ChatOwner::Main,
            kind: ChatInteractionKind::Question,
            native_request_id: None,
            prompt: "Fail open or closed?".to_owned(),
            reason: None,
            state: ChatInteractionState::Answered,
            response: Some("Fail open".to_owned()),
            tool_id: None,
            asked_at: None,
            resolved_at: None,
        };
        let Item::Request {
            answer, turn_id, ..
        } = request(&interaction, &ChatLive::idle(), "Codex", &[])
        else {
            panic!("an interaction is a request");
        };
        assert_eq!(answer.as_deref(), Some("Fail open"));
        assert_eq!(turn_id.as_deref(), Some("turn"));
    }

    #[test]
    fn a_turn_gives_its_timing_and_how_it_ended_beside_its_marker() {
        let turn = |state, detail: Option<&str>| {
            ChatItem::Turn(ChatTurn {
                model: None,
                harness: String::new(),
                id: "turn".to_owned(),
                position: 0,
                native_turn_id: None,
                state,
                detail: detail.map(str::to_owned),
                problem: None,
                problem_resets_at: None,
                ending: None,
                started_at: "2026-11-10T10:00:00Z".to_owned(),
                ended_at: Some("2026-11-10T10:00:40Z".to_owned()),
                origin: None,
                branch_point_id: None,
            })
        };
        let outcome = |record: &ChatItem| match items(
            record,
            &chat(None),
            &ChatLive::idle(),
            None,
            &Tracker::default(),
        )
        .as_slice()
        {
            [
                Item::Turn {
                    outcome,
                    started_at,
                    ended_at,
                    ..
                },
                rest @ ..,
            ] => {
                assert_eq!(started_at, "2026-11-10T10:00:00Z");
                assert_eq!(ended_at.as_deref(), Some("2026-11-10T10:00:40Z"));
                (*outcome, rest.len())
            }
            other => panic!("expected the turn's timing first: {other:?}"),
        };
        assert_eq!(
            outcome(&turn(ChatTurnState::Completed, None)),
            ("completed", 0)
        );
        assert_eq!(
            outcome(&turn(ChatTurnState::Interrupted, None)),
            ("stopped", 1)
        );
        assert_eq!(outcome(&turn(ChatTurnState::Failed, None)), ("failed", 1));
        assert_eq!(
            outcome(&turn(ChatTurnState::Unknown, Some(STOPPED_BY_TICKETD))),
            ("quit", 1)
        );
        assert_eq!(outcome(&turn(ChatTurnState::Unknown, None)), ("lost", 1));

        // L15: the end marker says why ticketd stopped the turn, whether the harness
        // reported it interrupted (Codex) or never did (Claude Code's closed bridge).
        let marker = |record: &ChatItem| match items(
            record,
            &chat(None),
            &ChatLive::idle(),
            None,
            &Tracker::default(),
        )
        .as_slice()
        {
            [Item::Turn { .. }, Item::Marker { reason, .. }] => *reason,
            other => panic!("expected the turn and its marker: {other:?}"),
        };
        let taken_over = Some(StopReason::TakenOver.detail());
        assert_eq!(
            marker(&turn(ChatTurnState::Unknown, taken_over)),
            "taken_over"
        );
        assert_eq!(
            marker(&turn(ChatTurnState::Interrupted, taken_over)),
            "taken_over"
        );
        assert_eq!(
            marker(&turn(
                ChatTurnState::Unknown,
                Some(StopReason::TurnedOff.detail())
            )),
            "turned_off"
        );
        assert_eq!(
            marker(&turn(ChatTurnState::Unknown, Some(STOPPED_BY_TICKETD))),
            "quit"
        );
        assert_eq!(marker(&turn(ChatTurnState::Interrupted, None)), "stopped");

        // A turn that records its ending is read from it, not from its wording; each
        // reason ticketd stops a Chat for has its own marker.
        let ended = |ending: &TurnEnding| {
            ChatItem::Turn(ChatTurn {
                model: None,
                harness: String::new(),
                id: "turn".to_owned(),
                position: 0,
                native_turn_id: None,
                state: ChatTurnState::Unknown,
                detail: ending.detail(),
                problem: None,
                problem_resets_at: None,
                ending: Some(ending.key()),
                started_at: "2026-11-10T10:00:00Z".to_owned(),
                ended_at: Some("2026-11-10T10:00:40Z".to_owned()),
                origin: None,
                branch_point_id: None,
            })
        };
        for (reason, expected) in [
            (StopReason::Restore, "restore"),
            (StopReason::Trashed, "trashed"),
            (StopReason::ExplicitResume, "explicit_resume"),
            (StopReason::StorageFailed, "storage_failed"),
        ] {
            let record = ended(&TurnEnding::StoppedByTicketd(reason));
            assert_eq!(marker(&record), expected);
            assert_eq!(outcome(&record), ("quit", 1));
        }

        // The stored failure kind, not the wording, says a turn ran into a usage limit.
        let mut limited = ended(&TurnEnding::Failed {
            kind: ProblemKind::QuotaExhausted,
            message: Some("Try again later.".to_owned()),
            resets_at: None,
        });
        if let ChatItem::Turn(turn) = &mut limited {
            turn.problem = Some("quota_exhausted".to_owned());
        }
        assert!(matches!(
            items(
                &limited,
                &chat(None),
                &ChatLive::idle(),
                None,
                &Tracker::default()
            )
            .as_slice(),
            [
                _,
                Item::Marker {
                    usage_limit: Some(true),
                    ..
                }
            ]
        ));
    }

    /// The marker names are a closed set shared with the frontend, which keeps its own
    /// copy (`client.ts` validates them, `model.ts` words each for the transcript). A reason added on
    /// one side only would reach the transcript as an unreadable marker.
    #[test]
    fn the_frontends_markers_are_the_ones_ticketd_stops_a_turn_with() {
        let client = include_str!("../../src/features/chats/client.ts");
        let transcript = include_str!("../../src/features/chats/model.ts");
        let list = client
            .split(" reason: z.enum([")
            .nth(1)
            .and_then(|rest| rest.split("]),").next())
            .expect("the marker reasons in client.ts");
        let frontend: std::collections::BTreeSet<&str> = list
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .flat_map(|line| line.split('"').skip(1).step_by(2))
            .collect();
        // Said by the harness or by the turn's ending, not by a reason ticketd stopped it.
        let others = [
            "stopped",
            "stop_unconfirmed",
            "failed",
            "note",
            "warning",
            "sub_agents_stopped",
        ];
        let ticketd: std::collections::BTreeSet<&str> = StopReason::ALL
            .iter()
            .map(|reason| reason.marker())
            .collect();
        let named: std::collections::BTreeSet<&str> = frontend
            .iter()
            .copied()
            .filter(|marker| !others.contains(marker))
            .collect();
        assert_eq!(named, ticketd, "client.ts and StopReason disagree");
        for marker in &ticketd {
            assert!(
                transcript.contains(&format!("case \"{marker}\":")),
                "model.ts has no wording for {marker}"
            );
        }
    }

    #[test]
    fn a_step_carries_its_output_s_last_lines_and_says_how_much_there_is() {
        let lines: Vec<String> = (1..=30).map(|n| format!("line {n}")).collect();
        let output = format!("{}\n", lines.join("\n"));
        let long = claude_step(&tool("Bash", "ls", ChatToolState::Completed, Some(&output)));
        let tail = format!("{}\n", lines[10..].join("\n"));
        assert_eq!(long.output.as_deref(), Some(tail.as_str()));
        assert_eq!(
            long.full_output,
            Some(super::FullOutput {
                tool_id: "t".to_owned(),
                bytes: output.len(),
            })
        );
        // One long line is cut too, on a character boundary.
        let wide = "é".repeat(5000);
        let cut = claude_step(&tool("Bash", "ls", ChatToolState::Completed, Some(&wide)));
        assert!(cut.output.as_deref().is_some_and(|tail| tail.len() <= 4096));
        // Output that fits is all there, with nothing more to read.
        let short = claude_step(&tool("Bash", "ls", ChatToolState::Completed, Some("ok\n")));
        assert_eq!(
            (short.output.as_deref(), short.full_output),
            (Some("ok\n"), None)
        );
    }

    #[test]
    fn a_running_step_keeps_when_the_host_recorded_it() {
        let mut running = tool(
            "Read",
            r#"{"file_path":"a.ts"}"#,
            ChatToolState::Running,
            None,
        );
        running.started_at = Some("2026-11-10T10:00:05Z".to_owned());
        let step = &steps(&running, "claude-code", &claude_chat(Some("turn")), None)[0];
        assert_eq!(
            (step.state, step.started_at.as_deref()),
            ("running", Some("2026-11-10T10:00:05Z"))
        );
    }

    fn ticket(reference: &str, title: &str) -> super::LinkedRecord {
        super::LinkedRecord::Ticket {
            id: format!("id-{reference}"),
            reference: reference.to_owned(),
            title: title.to_owned(),
            status: "Todo".to_owned(),
            project_status: None,
        }
    }

    fn titled(title: &str) -> Chat {
        Chat {
            title: Some(title.to_owned()),
            ..chat(None)
        }
    }

    /// What the Chat view makes of a stored title, the Chat's links and its first line.
    fn shown(title: &str, links: &[super::LinkedRecord], first_line: Option<&str>) -> String {
        let around = super::Surroundings {
            links: links.to_vec(),
            first_line: first_line.map(str::to_owned),
            ..Default::default()
        };
        super::display_title(&titled(title), &around)
    }

    #[test]
    fn a_title_starting_with_a_linked_reference_is_the_rest_of_the_line() {
        let linked = [ticket("T-12", "Design the attachment review UI")];
        assert_eq!(
            shown(
                "Work on T-12: Design the attachment review UI",
                &linked,
                None
            ),
            "Design the attachment review UI"
        );
        // The reference is another ticket's, or no ticket is linked: nothing to drop.
        assert_eq!(
            shown("Work on T-99: Design it", &linked, None),
            "Work on T-99: Design it"
        );
        assert_eq!(
            shown("Work on T-12: Design it", &[], None),
            "Work on T-12: Design it"
        );
        assert_eq!(shown("Fix the login", &linked, None), "Fix the login");
        // Only the lead is dropped; a title that is only the lead stays whole.
        assert_eq!(shown("Work on T-12: ", &linked, None), "Work on T-12: ");
    }

    #[test]
    fn a_title_that_starts_with_the_linked_tickets_title_is_that_title() {
        // "Work on <ref>: <ticket title><sep><prompt>", with either separator.
        let linked = [ticket("T-12", "Improve the export dialog")];
        for line in [
            "Work on T-12: Improve the export dialog: also add a progress bar",
            "Work on T-12: Improve the export dialog - also add a progress bar",
        ] {
            assert_eq!(
                shown(line, &linked, Some(line)),
                "Improve the export dialog"
            );
        }
        // The prompt cut it inside the separator.
        assert_eq!(
            shown("Work on T-12: Improve the export dialog:", &linked, None),
            "Improve the export dialog"
        );
        // Not the ticket's title, or no separator after it: the rest of the line.
        assert_eq!(
            shown("Work on T-12: Improve the export dialogs", &linked, None),
            "Improve the export dialogs"
        );
        assert_eq!(
            shown(
                "Work on T-12: Make it faster: also add a progress bar",
                &linked,
                None
            ),
            "Make it faster: also add a progress bar"
        );
        // A ticket title longer than the limit is cut at a word, as for a cut line.
        let long =
            "Design the attachment review experience for every kind of record a Chat can link to";
        let linked = [ticket("T-12", long)];
        let line = format!("Work on T-12: {long}: and then the settings page");
        let title = shown(&line, &linked, Some(&line));
        assert!(
            title.ends_with('…') && title.chars().count() <= 80,
            "{title}"
        );
        assert!(long.starts_with(title.trim_end_matches('…')), "{title}");
    }

    #[test]
    fn a_cut_title_never_ends_in_punctuation_before_the_ellipsis() {
        // Not linked: a legacy title cut mid-word, whose last whole word is a dash.
        let line = format!("{}- andromeda and more", "word ".repeat(15));
        let stored: String = line.chars().take(80).collect();
        let title = shown(&stored, &[], Some(&line));
        assert!(title.ends_with('…'), "{title}");
        assert!(
            !title
                .trim_end_matches('…')
                .ends_with([' ', '-', '–', '—', ':', ',', ';']),
            "{title}"
        );
        // A new title cut at a word keeps no colon or dash either.
        let long = format!(
            "{}: {}",
            "Explain the retry queue and its limits",
            "x".repeat(60)
        );
        assert_eq!(
            super::cut_at_word(&long, 42),
            "Explain the retry queue and its limits…"
        );
        assert_eq!(
            super::cut_at_word("Explain the retry queue and its limits - and more", 41),
            "Explain the retry queue and its limits…"
        );
    }

    #[test]
    fn a_title_cut_mid_word_at_eighty_characters_is_cut_again_at_a_word() {
        let line = "Work on T-12: Design the attachment review UI for this user flow and the settings page";
        let stored: String = line.chars().take(80).collect();
        assert_eq!(stored.chars().count(), 80);
        // The linked ticket's own title starts the same: it is the title.
        let linked = [ticket(
            "T-12",
            "Design the attachment review UI for this user flow and the settings page",
        )];
        assert_eq!(
            shown(&stored, &linked, Some(line)),
            "Design the attachment review UI for this user flow and the settings page"
        );
        // Not linked: the cut falls back to a word.
        let line =
            "Explain how the retry queue decides which Chats to send after a restart, in detail";
        let plain: String = line.chars().take(80).collect();
        let shown_title = shown(&plain, &[], Some(line));
        assert_eq!(
            shown_title,
            "Explain how the retry queue decides which Chats to send after a restart, in…"
        );
        assert!(shown_title.chars().count() <= 80);
        // A short title, or one a word cut already ended, is left alone.
        assert_eq!(shown("Short one", &[], Some("Short one")), "Short one");
        let cut = super::cut_at_word(&"word ".repeat(30), 80);
        assert_eq!(shown(&cut, &[], Some(&"word ".repeat(30))), cut);
    }

    #[test]
    fn a_first_line_of_exactly_eighty_characters_was_never_cut() {
        let whole =
            "Explain how the retry queue decides which Chats to send after a restart, in deta";
        assert_eq!(whole.chars().count(), 80);
        assert_eq!(shown(whole, &[], Some(whole)), whole);
        // With no first message to compare, the title is what is stored.
        assert_eq!(shown(whole, &[], None), whole);
    }

    #[test]
    fn a_legacy_title_that_lost_its_trailing_space_is_still_a_cut() {
        // Cut at 80 characters, then trimmed to 79 by the space that ended it: its
        // last word was whole.
        let stored = format!("{}abcd", "word ".repeat(15));
        assert_eq!(stored.chars().count(), 79);
        let line = format!("{stored} and the rest of the line");
        assert_eq!(shown(&stored, &[], Some(&line)), format!("{stored}…"));
    }

    #[test]
    fn a_turn_is_worded_by_the_first_record_the_agent_changed() {
        let changes = |id: &str, turn: &str, input: &str| {
            ChatItem::Tool(ChatTool {
                id: id.to_owned(),
                turn_id: Some(turn.to_owned()),
                owner: ChatOwner::Main,
                ..tool(
                    ticketd_chat_host::AGENT_CHANGES_RECORD_NAME,
                    input,
                    ChatToolState::Completed,
                    None,
                )
            })
        };
        let moved =
            r#"{"kind":"status","reference":"T-12","title":"Demo","from":"Todo","to":"In review"}"#;
        let posted = r#"{"kind":"update","reference":"T-12","excerpt":"Done"}"#;
        let later = r#"{"kind":"update","reference":"T-13","excerpt":"Next"}"#;
        let wording = |tracker: &Tracker| {
            tracker
                .first_change()
                .as_ref()
                .map(ticketd_chat_host::attention::change_line)
        };
        // Moved, then posted an update: in one call, and across two.
        let one_call = Tracker::from_items(&[changes("a", "t1", &format!("[{moved},{posted}]"))]);
        assert_eq!(
            wording(&one_call).as_deref(),
            Some("Moved T-12 to In review")
        );
        let two_calls = Tracker::from_items(&[
            changes("a", "t1", &format!("[{moved}]")),
            changes("b", "t1", &format!("[{posted}]")),
        ]);
        assert_eq!(
            wording(&two_calls).as_deref(),
            Some("Moved T-12 to In review")
        );
        // Todo -> In progress -> In review, with an update between: the row says the net
        // move, and a call shown again is not counted twice.
        let progress = r#"{"kind":"status","reference":"T-12","title":"Demo","from":"Todo","to":"In progress"}"#;
        let review = r#"{"kind":"status","reference":"T-12","title":"Demo","from":"In progress","to":"In review"}"#;
        let mut netted = Tracker::from_items(&[
            changes("a", "t1", &format!("[{progress}]")),
            changes("b", "t1", &format!("[{posted}]")),
            changes("c", "t1", &format!("[{review}]")),
            changes("c", "t1", &format!("[{review}]")),
        ]);
        assert_eq!(wording(&netted).as_deref(), Some("Moved T-12 to In review"));
        // A move that ends where it began leaves the update to lead.
        netted.note(&changes(
            "d",
            "t1",
            &format!(
                "[{}]",
                review.replace(
                    r#""from":"In progress","to":"In review""#,
                    r#""from":"In review","to":"Todo""#,
                )
            ),
        ));
        assert_eq!(
            wording(&netted).as_deref(),
            Some("Posted an update on T-12")
        );
        // The next turn is worded by its own first change.
        let next = Tracker::from_items(&[
            changes("a", "t1", &format!("[{moved}]")),
            changes("b", "t2", &format!("[{later}]")),
        ]);
        assert_eq!(wording(&next).as_deref(), Some("Posted an update on T-13"));
    }

    /// The records row says the turn's net changes (one rule, in the Chat host), and an
    /// earlier turn's row is netted by its own calls, not the latest turn's.
    #[test]
    fn a_records_item_carries_its_turns_net_changes_and_keeps_the_raw_ones() {
        use super::{ChatAgentChange, item};
        let call = |id: &str, turn: &str, input: &str| {
            ChatItem::Tool(ChatTool {
                id: id.to_owned(),
                turn_id: Some(turn.to_owned()),
                owner: ChatOwner::Main,
                ..tool(
                    ticketd_chat_host::AGENT_CHANGES_RECORD_NAME,
                    input,
                    ChatToolState::Completed,
                    None,
                )
            })
        };
        let status = |reference: &str, from: &str, to: &str| {
            format!(
                r#"{{"kind":"status","reference":"{reference}","title":"Demo","from":"{from}","to":"{to}"}}"#
            )
        };
        let posted = r#"{"kind":"update","reference":"T-12","excerpt":"Done"}"#;
        let first = call(
            "a",
            "t1",
            &format!("[{}]", status("T-12", "Todo", "In progress")),
        );
        let update = call("b", "t1", &format!("[{posted}]"));
        let second = call(
            "c",
            "t1",
            &format!("[{}]", status("T-12", "In progress", "In review")),
        );
        let later = call("d", "t2", &format!("[{}]", status("T-13", "Todo", "Done")));
        let tracker =
            Tracker::from_items(&[first.clone(), update.clone(), second.clone(), later.clone()]);
        let live = ChatLive::idle();
        let read = |record: &ChatItem| {
            let Some(Item::Records { changes, net, .. }) =
                item(record, &chat(None), &live, None, &tracker)
            else {
                panic!("a records item");
            };
            (changes.len(), net)
        };
        let moved = |reference: &str, from: &str, to: &str| ChatAgentChange::Status {
            reference: reference.to_owned(),
            title: "Demo".to_owned(),
            from: from.to_owned(),
            to: to.to_owned(),
            from_project_status: None,
            to_project_status: None,
        };
        // The turn's last call carries the whole turn, netted; its own change stays raw.
        let (raw, net) = read(&second);
        assert_eq!(raw, 1);
        assert_eq!(
            net,
            [
                moved("T-12", "Todo", "In review"),
                serde_json::from_str::<ChatAgentChange>(posted).unwrap(),
            ]
        );
        // Another turn's row is netted by that turn's calls only.
        assert_eq!(read(&later).1, [moved("T-13", "Todo", "Done")]);
        // A move that ends where it began is no net change.
        let back = Tracker::from_items(&[
            first.clone(),
            call(
                "e",
                "t1",
                &format!("[{}]", status("T-12", "In progress", "Todo")),
            ),
        ]);
        let Some(Item::Records { net, .. }) = item(&first, &chat(None), &live, None, &back) else {
            panic!("a records item");
        };
        assert!(net.is_empty(), "{net:?}");
    }

    /// A steer starts a new segment of its turn, and each segment's records row says
    /// only its own changes; the list row says the first sentence of the last one.
    #[test]
    fn a_steer_splits_a_turns_net_changes_into_segments() {
        use super::{ChatAgentChange, item};
        use ticketd_core::{
            ChatDelivery, ChatMessage, ChatRole, ChatSubmissionAttempt, ChatSubmissionIntent,
        };
        let call = |id: &str, input: &str| {
            ChatItem::Tool(ChatTool {
                id: id.to_owned(),
                turn_id: Some("t1".to_owned()),
                owner: ChatOwner::Main,
                ..tool(
                    ticketd_chat_host::AGENT_CHANGES_RECORD_NAME,
                    input,
                    ChatToolState::Completed,
                    None,
                )
            })
        };
        let status = |from: &str, to: &str| {
            format!(
                r#"{{"kind":"status","reference":"T-12","title":"Demo","from":"{from}","to":"{to}"}}"#
            )
        };
        let posted = r#"{"kind":"update","reference":"T-12","excerpt":"Done"}"#;
        let steer = ChatItem::Message(ChatMessage {
            id: "m".to_owned(),
            position: 3,
            role: ChatRole::User,
            text: "Also post an update".to_owned(),
            attachments: Vec::new(),
            complete: true,
            turn_id: Some("t1".to_owned()),
            native_sub_agent_run_id: None,
            owner: ChatOwner::Main,
            queued: false,
            held: false,
            editing: false,
            requires_link_context: false,
            handover: None,
            note: None,
            attempts: vec![ChatSubmissionAttempt {
                id: "a".to_owned(),
                intent: ChatSubmissionIntent::Steer,
                delivery: ChatDelivery::Acknowledged,
                turn_id: Some("t1".to_owned()),
                detail: None,
                decision: None,
                recorded_at: String::new(),
            }],
            created_at: String::new(),
        });
        let first = call(
            "a",
            &format!("[{},{posted}]", status("Todo", "In progress")),
        );
        let second = call("b", &format!("[{}]", status("In progress", "In review")));
        let records = [first.clone(), steer.clone(), second.clone()];
        let live = ChatLive::idle();
        // A snapshot reads the whole history, a live view one record at a time: the
        // same segments either way, and a steer shown again is not a second one.
        let mut streamed = Tracker::default();
        for record in &records {
            streamed.note(record);
        }
        streamed.note(&steer);
        for tracker in [Tracker::from_items(&records), streamed] {
            let net = |record: &ChatItem| {
                let Some(Item::Records { net, .. }) =
                    item(record, &chat(None), &live, None, &tracker)
                else {
                    panic!("a records item");
                };
                net
            };
            let moved = |from: &str, to: &str| ChatAgentChange::Status {
                reference: "T-12".to_owned(),
                title: "Demo".to_owned(),
                from: from.to_owned(),
                to: to.to_owned(),
                from_project_status: None,
                to_project_status: None,
            };
            assert_eq!(
                net(&first),
                [
                    moved("Todo", "In progress"),
                    serde_json::from_str::<ChatAgentChange>(posted).unwrap()
                ]
            );
            // Not netted with the first segment's move or its update.
            assert_eq!(net(&second), [moved("In progress", "In review")]);
            assert_eq!(
                tracker
                    .first_change()
                    .as_ref()
                    .map(ticketd_chat_host::attention::change_line)
                    .as_deref(),
                Some("Moved T-12 to In review")
            );
        }
    }

    #[test]
    fn a_new_chats_title_is_cut_at_a_word_with_an_ellipsis() {
        assert_eq!(super::cut_at_word("Fix the login", 80), "Fix the login");
        let long = "Explain how the retry queue decides which Chats to send after a restart, in detail please";
        let cut = super::cut_at_word(long, 80);
        assert_eq!(
            cut,
            "Explain how the retry queue decides which Chats to send after a restart, in…"
        );
        // A cut right after a word keeps that word.
        let exact = format!("{} tail", "a".repeat(79));
        assert_eq!(
            super::cut_at_word(&exact, 80),
            format!("{}…", "a".repeat(79))
        );
        // One long word has no word to cut at.
        let one = "x".repeat(120);
        assert_eq!(super::cut_at_word(&one, 80), format!("{}…", "x".repeat(79)));
    }

    #[test]
    fn a_delayed_checkpoint_keeps_the_streamed_response_in_the_feed() {
        use ticketd_core::{ChatMessage, ChatRole};

        let mut tracker = Tracker::default();
        assert!(tracker.stream_text("m", "turn", "Read the handler"));
        let chat = chat(Some("turn"));
        let show = |tracker: &mut Tracker, text: &str, complete| {
            let mut record = ChatItem::Message(ChatMessage {
                id: "m".to_owned(),
                position: 2,
                role: ChatRole::Assistant,
                text: text.to_owned(),
                attachments: Vec::new(),
                complete,
                turn_id: Some("turn".to_owned()),
                owner: ChatOwner::Main,
                queued: false,
                held: false,
                editing: false,
                requires_link_context: false,
                handover: None,
                note: None,
                attempts: Vec::new(),
                created_at: "2026-11-25T09:30:00.000Z".to_owned(),
                native_sub_agent_run_id: None,
            });
            tracker.note_for_feed(&mut record);
            view_of(&record, tracker, &chat)
        };

        let checkpoint = show(&mut tracker, "Read the", false);
        assert_eq!(checkpoint[0]["text"], "Read the handler");
        assert_eq!(checkpoint[0]["at"], "2026-11-25T09:30:00.000Z");

        assert!(!tracker.stream_text("m", "turn", " and tests"));
        let response = view_of(&tracker.dependents()[0], &tracker, &chat);
        assert_eq!(response[0]["text"], "Read the handler and tests");

        let advanced = show(&mut tracker, "Read the handler and tests.", false);
        assert_eq!(advanced[0]["text"], "Read the handler and tests.");

        let final_response = show(&mut tracker, "Done.", true);
        assert_eq!(final_response[0]["text"], "Done.");
        assert_eq!(final_response[0]["state"], "complete");
        assert!(tracker.dependents().is_empty());
    }

    #[test]
    fn a_chat_summary_keeps_creation_time_alongside_its_newest_activity() {
        use ticketd_core::{ChatMessage, ChatRole};
        let turn = ChatTurn {
            model: None,
            harness: String::new(),
            id: "turn".to_owned(),
            position: 1,
            native_turn_id: None,
            state: ChatTurnState::Active,
            detail: None,
            problem: None,
            problem_resets_at: None,
            ending: None,
            started_at: "2026-11-24T22:00:00Z".to_owned(),
            ended_at: None,
            origin: None,
            branch_point_id: None,
        };
        let message = ChatMessage {
            id: "m".to_owned(),
            position: 2,
            role: ChatRole::Assistant,
            text: "Looking".to_owned(),
            attachments: Vec::new(),
            complete: true,
            turn_id: Some("turn".to_owned()),
            native_sub_agent_run_id: None,
            owner: ChatOwner::Main,
            queued: false,
            held: false,
            editing: false,
            requires_link_context: false,
            handover: None,
            note: None,
            attempts: Vec::new(),
            created_at: "2026-11-25T09:30:00Z".to_owned(),
        };
        let mut running = tool("Read", "", ChatToolState::Running, None);
        running.started_at = Some("2026-11-25T09:41:00Z".to_owned());
        let mut tracker = Tracker::default();
        for item in [
            ChatItem::Turn(turn),
            ChatItem::Message(message),
            ChatItem::Tool(running),
        ] {
            tracker.note(&item);
        }
        assert_eq!(tracker.updated_at(), Some("2026-11-25T09:41:00Z"));
        // An older record seen later never moves it back.
        let mut older = tool("Read", "", ChatToolState::Completed, None);
        older.started_at = Some("2026-11-25T09:00:00Z".to_owned());
        tracker.note(&ChatItem::Tool(older));
        let chat = Chat {
            created_at: "2026-11-24T21:30:00Z".to_owned(),
            ..chat(Some("turn"))
        };
        let summary = super::summary(&chat, &ChatLive::idle(), &tracker, &Surroundings::default());
        assert_eq!(summary.created_at, chat.created_at);
        assert_eq!(summary.updated_at, "2026-11-25T09:41:00Z");
    }

    #[test]
    fn the_files_a_turn_changed_are_counted_for_the_list_row() {
        let files = json!({"files": [
            {"path": "a.ts", "kind": "added", "from": null, "added_lines": 3, "removed_lines": 0, "confirmed": true},
            {"path": "b.ts", "kind": "modified", "from": null, "added_lines": null, "removed_lines": null, "confirmed": false},
        ]});
        let record = tool(
            ticketd_chat_host::records::FILES_RECORD_NAME,
            &files.to_string(),
            ChatToolState::Completed,
            None,
        );
        let ended = ticketd_core::ChatTurn {
            model: None,
            harness: String::new(),
            id: "turn".to_owned(),
            position: 1,
            native_turn_id: None,
            state: ChatTurnState::Completed,
            detail: None,
            problem: None,
            problem_resets_at: None,
            ending: None,
            started_at: String::new(),
            ended_at: None,
            origin: None,
            branch_point_id: None,
        };
        let mut tracker = Tracker::default();
        assert_eq!(tracker.files_changed(), None);
        tracker.note(&ChatItem::Turn(ended));
        tracker.note(&ChatItem::Tool(record));
        assert_eq!(tracker.files_changed(), Some(2));
    }

    // --- Sub-agents -----------------------------------------------------------------

    use ticketd_core::{ChatSubAgent, ChatSubAgentRun, ChatSubAgentState, ChatSubAgentStopper};

    fn sub_agent_run(
        native: &str,
        run: i64,
        position: i64,
        state: ChatSubAgentState,
    ) -> ChatSubAgentRun {
        ChatSubAgentRun {
            id: format!("rec:{native}:run-{run}"),
            position,
            sub_agent: native.to_owned(),
            run,
            native_run_id: Some(format!("r{run}")),
            terminal_only: false,
            turn_id: Some("turn".to_owned()),
            tool_id: None,
            state,
            stopped_by: None,
            stop_reason: None,
            detail: None,
            started_at: "2026-11-27T10:00:00.000Z".to_owned(),
            ended_at: (state != ChatSubAgentState::Running)
                .then(|| "2026-11-27T10:02:40.000Z".to_owned()),
        }
    }

    fn sub_agent_record(
        native: &str,
        parent: Option<&str>,
        payload: serde_json::Value,
        runs: Vec<ChatSubAgentRun>,
    ) -> ChatSubAgent {
        ChatSubAgent {
            id: format!("rec:{native}"),
            native_id: native.to_owned(),
            parent: parent.map(str::to_owned),
            tool_id: Some("agent-step".to_owned()),
            background: false,
            payload: payload.to_string(),
            created_at: "2026-11-27T10:00:00.000Z".to_owned(),
            runs,
        }
    }

    fn owned_by(native: &str, id: &str, position: i64, state: ChatToolState) -> ChatTool {
        ChatTool {
            id: id.to_owned(),
            position,
            turn_id: Some("turn".to_owned()),
            owner: ChatOwner::SubAgent {
                native_id: native.to_owned(),
            },
            name: "Read".to_owned(),
            input: json!({"file_path": "/work/limiter/a.ts"}).to_string(),
            state,
            output: None,
            output_truncated: false,
            started_at: None,
        }
    }

    fn view_of(record: &ChatItem, tracker: &Tracker, chat: &Chat) -> Vec<serde_json::Value> {
        items(record, chat, &ChatLive::idle(), None, tracker)
            .iter()
            .map(|item| serde_json::to_value(item).unwrap())
            .collect()
    }

    fn started_by_the_harness(turn_id: &str, sub_agent: Option<&str>) -> ChatItem {
        ChatItem::Turn(ChatTurn {
            model: None,
            harness: String::new(),
            id: turn_id.to_owned(),
            position: 30,
            native_turn_id: None,
            state: ChatTurnState::Completed,
            detail: None,
            problem: None,
            problem_resets_at: None,
            ending: Some("completed".to_owned()),
            started_at: "2026-11-27T10:05:00Z".to_owned(),
            ended_at: Some("2026-11-27T10:06:00Z".to_owned()),
            origin: Some(ticketd_core::ChatTurnOrigin {
                by: ChatTurnStarter::Harness,
                sub_agent: sub_agent.map(str::to_owned),
            }),
            branch_point_id: None,
        })
    }

    #[test]
    fn a_turn_the_harness_started_says_who_and_which_sub_agent_it_follows() {
        let chat = claude_chat(None);
        let tracker = Tracker::default();
        let rows = view_of(&started_by_the_harness("t2", Some("a")), &tracker, &chat);
        assert_eq!(rows[0]["kind"], "turn");
        assert_eq!(
            rows[0]["origin"],
            json!({"by": "harness", "sub_agent": "a"})
        );
        let rows = view_of(&started_by_the_harness("t3", None), &tracker, &chat);
        assert_eq!(rows[0]["origin"], json!({"by": "harness"}));
        // A turn the person started says nothing.
        let mut person = started_by_the_harness("t4", None);
        if let ChatItem::Turn(turn) = &mut person {
            turn.origin = None;
        }
        assert!(view_of(&person, &tracker, &chat)[0].get("origin").is_none());
    }

    #[test]
    fn stopping_sub_agents_with_no_turn_is_a_counted_marker_and_the_rows_second_line() {
        let chat = claude_chat(None);
        let notice = ticketd_core::ChatNotice {
            id: "n1".to_owned(),
            position: 40,
            text: "You stopped 2 sub-agents.".to_owned(),
            created_at: "2026-11-27T10:07:00Z".to_owned(),
            from_harness: false,
            sub_agents_stopped: Some(2),
        };
        let mut tracker = Tracker::default();
        let record = ChatItem::Notice(notice);
        tracker.note(&started_by_the_harness("t2", None));
        tracker.note(&record);
        let rows = view_of(&record, &tracker, &chat);
        assert_eq!(rows[0]["kind"], "marker");
        assert_eq!(rows[0]["reason"], "sub_agents_stopped");
        assert_eq!(rows[0]["count"], 2);
        assert!(
            rows[0]
                .get("turn_id")
                .is_none_or(serde_json::Value::is_null)
        );
        assert_eq!(tracker.stopped_sub_agents(), Some(2));
        // A turn that starts after it takes the words back.
        let mut later = started_by_the_harness("t3", None);
        if let ChatItem::Turn(turn) = &mut later {
            turn.position = 50;
        }
        tracker.note(&later);
        assert_eq!(tracker.stopped_sub_agents(), None);
    }

    #[test]
    fn a_refused_steer_notice_reads_without_its_host_prefix() {
        assert_eq!(
            super::readable_notice(
                "refused_steer: \"/compact\" was not sent into the running turn."
            ),
            "\"/compact\" was not sent into the running turn."
        );
        assert_eq!(
            super::readable_notice("You stopped 2 sub-agents."),
            "You stopped 2 sub-agents."
        );
    }

    fn bg_task(
        id: &str,
        kind: BackgroundTaskKind,
        state: BackgroundTaskState,
        edit: impl FnOnce(&mut ChatBackgroundTask),
    ) -> ChatBackgroundTask {
        let mut task = ChatBackgroundTask {
            id: format!("bt-{id}"),
            native_id: format!("toolu_{id}"),
            run_id: None,
            kind,
            owner: None,
            tool_id: None,
            turn_id: None,
            state,
            stopped_by: None,
            stop_reason: None,
            title: Some(format!("Task {id}")),
            command: None,
            summary: None,
            output_file: None,
            output_preview: String::new(),
            detail: None,
            exit_code: None,
            payload: "{}".to_owned(),
            position: 1,
            started_at: "2026-12-05T10:00:00Z".to_owned(),
            ended_at: None,
            updated_at: "2026-12-05T10:00:00Z".to_owned(),
        };
        edit(&mut task);
        task
    }

    /// The pinned shape of `ChatState.background_tasks`; the frontend test parses the same file.
    #[test]
    fn background_task_views_match_the_pinned_fixture_the_frontend_parses() {
        use BackgroundTaskKind::*;
        use BackgroundTaskState::*;
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-05T10:05:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc);
        let claude = claude_chat(None);
        let claude_tasks = vec![
            bg_task("run", Command, Running, |task| {
                task.owner = Some("sa-tests".into());
                task.tool_id = Some("tool-bt-run".into());
                task.command = Some("npm test".into());
                task.summary = Some("12 of 40 tests".into());
                task.output_preview = "ok\n".into();
            }),
            bg_task("watch", Monitor, Running, |task| task.position = 2),
            bg_task("done", Command, Completed, |task| {
                task.position = 3;
                task.ended_at = Some("2026-12-05T10:02:00Z".into());
                task.output_file = Some("/tmp/claude/tasks/done.output".into());
            }),
            bg_task("stop", Command, Stopped, |task| {
                task.position = 4;
                task.stopped_by = Some(BackgroundTaskStopper::Person);
                task.stop_reason = Some("turned_off".into());
                task.ended_at = Some("2026-12-05T10:01:00Z".into());
                task.output_file = Some("/tmp/claude/tasks/stop.output".into());
            }),
            bg_task("lost", Workflow, Lost, |task| {
                task.position = 5;
                task.ended_at = Some("2026-12-05T10:03:00Z".into());
            }),
        ];
        let codex = chat(None);
        let codex_tasks = vec![
            bg_task("failed", Command, Failed, |task| {
                task.command = Some("cargo build".into());
                task.exit_code = Some(1);
                task.ended_at = Some("2026-12-05T10:01:30Z".into());
                task.output_preview = "error[E0425]\n".into();
                task.payload = "{\"output_bytes\":13}".into();
            }),
            bg_task("serve", Daemon, Running, |task| task.position = 2),
        ];
        let sent = json!({
            "claude-code": background_task_views(&claude_tasks, &claude, &TurnHarnesses::default(), now),
            "codex": background_task_views(&codex_tasks, &codex, &TurnHarnesses::default(), now),
        });
        let expected: serde_json::Value = serde_json::from_str(include_str!(
            "../../src/features/chats/background-tasks-view.fixture.json"
        ))
        .unwrap();
        assert_eq!(
            sent,
            expected,
            "the view now sends:\n{}",
            serde_json::to_string_pretty(&sent).unwrap()
        );
    }

    #[test]
    fn a_task_is_stoppable_only_while_it_runs_and_its_harness_can_stop_one() {
        use BackgroundTaskKind::Command;
        let running = bg_task("a", Command, BackgroundTaskState::Running, |_| {});
        let ended = bg_task("b", Command, BackgroundTaskState::Completed, |_| {});
        assert!(background_task_stoppable(&running, "claude-code"));
        assert!(background_task_stoppable(&running, "codex"));
        assert!(!background_task_stoppable(&running, "antigravity"));
        assert!(!background_task_stoppable(&ended, "claude-code"));
        assert!(!background_task_stoppable(&running, "unknown"));
    }

    #[test]
    fn a_restored_codex_chat_displays_the_local_name_and_keeps_its_verifier_private() {
        let mut chat = chat(None);
        let id = uuid::Uuid::new_v4();
        chat.codex_account = Some(ticketd_core::CodexAccount {
            id,
            name: "Work".into(),
            recovery: Some("private".into()),
        });
        let around = Surroundings {
            local_codex_name: Some("Work (restored)".into()),
            ..Surroundings::default()
        };
        let state = chat_state(&chat, &ChatLive::idle(), &Tracker::default(), &around);
        assert_eq!(
            serde_json::to_value(state.codex_account).unwrap(),
            json!({
                "id": id, "name": "Work (restored)", "can_restore": true
            })
        );
    }

    #[test]
    fn a_chat_state_carries_the_harnesses_mark_id_for_known_harnesses() {
        for (harness_id, expected_mark) in [
            ("codex", Some("codex")),
            ("claude-code", Some("claude-code")),
            ("antigravity", Some("antigravity")),
            ("unknown-harness", None),
        ] {
            let mut chat = claude_chat(None);
            chat.harness = harness_id.to_owned();
            let state = chat_state(
                &chat,
                &ChatLive::idle(),
                &Tracker::default(),
                &Surroundings::default(),
            );
            assert_eq!(state.harness.mark_id, expected_mark);
            let encoded = serde_json::to_value(&state.harness).unwrap();
            match expected_mark {
                Some(mark) => assert_eq!(
                    encoded.get("mark_id").and_then(|value| value.as_str()),
                    Some(mark)
                ),
                None => assert!(encoded.get("mark_id").is_none()),
            }
        }
    }

    #[test]
    fn a_chat_state_has_no_tasks_key_until_one_exists_and_names_lost_ones_in_the_notice() {
        let chat = claude_chat(None);
        let live = ChatLive::idle();
        let around = Surroundings::default();
        let none =
            serde_json::to_value(chat_state(&chat, &live, &Tracker::default(), &around)).unwrap();
        assert!(none.get("background_tasks").is_none());
        assert!(none.get("restart_notice").is_none());

        let task = bg_task(
            "x",
            BackgroundTaskKind::Command,
            BackgroundTaskState::Lost,
            |_| {},
        );
        let tracker = Tracker::default().with_background_tasks(std::slice::from_ref(&task));
        let around = Surroundings {
            background_restart_notice: vec!["bt-x".to_owned()],
            ..Surroundings::default()
        };
        let state = serde_json::to_value(chat_state(&chat, &live, &tracker, &around)).unwrap();
        assert_eq!(state["background_tasks"][0]["state"], "lost");
        assert_eq!(
            state["restart_notice"],
            json!({"sub_agents": [], "background_tasks": ["bt-x"], "resume": true})
        );
    }

    #[test]
    fn a_noted_task_replaces_its_record_and_the_quiet_count_is_running_monitors_and_daemons() {
        use BackgroundTaskKind::*;
        let mut tracker = Tracker::default().with_background_tasks(&[
            bg_task("m", Monitor, BackgroundTaskState::Running, |_| {}),
            bg_task("c", Command, BackgroundTaskState::Running, |task| {
                task.position = 2
            }),
        ]);
        assert_eq!(attention::quiet_tasks(&tracker.background_tasks), 1);
        tracker.note_background_task(&bg_task(
            "d",
            Daemon,
            BackgroundTaskState::Running,
            |task| {
                task.position = 3;
            },
        ));
        assert_eq!(attention::quiet_tasks(&tracker.background_tasks), 2);
        tracker.note_background_task(&bg_task("m", Monitor, BackgroundTaskState::Stopped, |_| {}));
        assert_eq!(attention::quiet_tasks(&tracker.background_tasks), 1);
        let ids: Vec<_> = tracker
            .background_task_views(&claude_chat(None))
            .into_iter()
            .map(|view| view.id)
            .collect();
        assert_eq!(ids, ["bt-m", "bt-c", "bt-d"]);
    }

    #[test]
    fn a_task_id_used_again_is_listed_as_a_reopened_window_lists_it() {
        use BackgroundTaskKind::Command;
        let at = |id: &str, position: i64| {
            bg_task(id, Command, BackgroundTaskState::Completed, move |task| {
                task.position = position;
            })
        };
        // "a" moved aside under an ID of its own, and a newer task took its ID.
        let saved = [at("a:1", 1), at("b", 2), at("a", 3)];
        let mut open = Tracker::from_items(&[]).with_background_tasks(&[at("a", 1), at("b", 2)]);
        for changed in [at("a:1", 1), at("a", 3)] {
            open.note_background_task(&changed);
        }
        let reopened = Tracker::from_items(&[]).with_background_tasks(&saved);
        let listed = |tracker: &Tracker| {
            tracker
                .background_task_views(&claude_chat(None))
                .into_iter()
                .map(|view| view.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(listed(&open), listed(&reopened));
    }

    #[test]
    fn the_monitoring_rank_serialises_in_snake_case() {
        assert_eq!(
            serde_json::to_value(attention::Rank::Monitoring).unwrap(),
            json!("monitoring")
        );
    }

    #[test]
    fn a_restart_notice_names_the_lost_sub_agents_and_whether_the_harness_can_resume_them() {
        let tracker = Tracker::default();
        let around = Surroundings::default();
        let live = ChatLive::idle();
        // Nothing held: the field is absent.
        let none = chat_state(&claude_chat(None), &live, &tracker, &around);
        assert!(none.restart_notice.is_none());
        let json = serde_json::to_value(&none).unwrap();
        assert!(json.get("restart_notice").is_none());

        let mut held = claude_chat(None);
        held.restart_notice = vec!["task_a".to_owned(), "task_b".to_owned()];
        let state = chat_state(&held, &live, &tracker, &around);
        assert_eq!(
            serde_json::to_value(&state).unwrap()["restart_notice"],
            json!({"sub_agents": ["task_a", "task_b"], "resume": true})
        );
        // Codex cannot resume one.
        let mut codex = chat(None);
        codex.restart_notice = vec!["thr_2".to_owned()];
        assert_eq!(
            serde_json::to_value(chat_state(&codex, &live, &tracker, &around)).unwrap()["restart_notice"],
            json!({"sub_agents": ["thr_2"], "resume": false})
        );
    }

    #[test]
    fn a_message_that_carried_a_note_shows_exactly_what_ticketd_added() {
        let chat = claude_chat(None);
        let note = ticketd_core::ChatMessageNote {
            kind: ticketd_core::ChatMessageNoteKind::LostSubAgents,
            sub_agents: vec!["task_a".to_owned()],
            background_tasks: Vec::new(),
            text: "From ticketd: this sub-agent was running when ticketd quit and is not running now: Find limiter bypasses. You can resume it.".to_owned(),
        };
        let mut message = ticketd_core::ChatMessage {
            id: "m".to_owned(),
            position: 2,
            role: ticketd_core::ChatRole::User,
            text: "Pick the review back up.".to_owned(),
            attachments: Vec::new(),
            complete: true,
            turn_id: None,
            native_sub_agent_run_id: None,
            owner: ticketd_core::ChatOwner::Main,
            queued: false,
            held: false,
            editing: false,
            requires_link_context: false,
            handover: None,
            note: None,
            attempts: vec![ticketd_core::ChatSubmissionAttempt {
                id: "a".to_owned(),
                intent: ticketd_core::ChatSubmissionIntent::NewTurn,
                delivery: ticketd_core::ChatDelivery::Acknowledged,
                turn_id: None,
                detail: None,
                decision: None,
                recorded_at: "2026-11-27T10:00:00Z".to_owned(),
            }],
            created_at: "2026-11-27T10:00:00Z".to_owned(),
        };
        let record = ChatItem::Message(message.clone());
        let plain = view_of(&record, &Tracker::default(), &chat);
        assert!(plain[0].get("note").is_none());
        message.note = Some(note);
        let record = ChatItem::Message(message);
        let shown = view_of(&record, &Tracker::default(), &chat);
        assert_eq!(
            shown[0]["note"],
            json!({
                "kind": "lost_sub_agents",
                "sub_agents": ["task_a"],
                "text": "From ticketd: this sub-agent was running when ticketd quit and is not running now: Find limiter bypasses. You can resume it."
            })
        );
    }

    #[test]
    fn with_only_sub_agents_running_no_turn_does() {
        let chat = chat(None);
        let tracker = Tracker::default();
        let around = Surroundings::default();
        let working = ChatLive {
            activity: Activity::Working,
            sub_agents: 2,
            ..ChatLive::idle()
        };
        let state = chat_state(&chat, &working, &tracker, &around);
        assert_eq!(
            (state.activity, state.turn_running),
            ("working", Some(false))
        );
        assert!(state.doing.is_none(), "no working line without a turn");
        let starting = ChatLive {
            activity: Activity::Working,
            sub_agent_starting: true,
            ..ChatLive::idle()
        };
        assert_eq!(
            chat_state(&chat, &starting, &tracker, &around).turn_running,
            Some(false)
        );
        // The main agent about to resume counts as the same.
        let waking = ChatLive {
            activity: Activity::Working,
            waking: true,
            ..ChatLive::idle()
        };
        assert_eq!(
            chat_state(&chat, &waking, &tracker, &around).turn_running,
            Some(false)
        );
        // Nothing runs, or a turn does: the field is absent.
        let idle = chat_state(&chat, &ChatLive::idle(), &tracker, &around);
        assert_eq!(idle.turn_running, None);
        let with_turn = chat_state(
            &super::tests::chat(Some("turn")),
            &working,
            &tracker,
            &around,
        );
        assert_eq!(with_turn.turn_running, None);
    }

    #[test]
    fn a_run_is_one_row_for_the_agent_that_started_it_and_a_turn_of_its_own() {
        let chat = claude_chat(Some("turn"));
        let outer = sub_agent_record(
            "a",
            None,
            json!({"description": "Review the limiter code"}),
            vec![sub_agent_run("a", 1, 10, ChatSubAgentState::Running)],
        );
        let inner = sub_agent_record(
            "b",
            Some("a"),
            json!({"description": "Check the tests"}),
            vec![sub_agent_run("b", 1, 20, ChatSubAgentState::Completed)],
        );
        let tracker = Tracker::from_snapshot(&[], &[outer.clone(), inner.clone()]);

        let direct = view_of(
            &ChatItem::SubAgentRun(outer.runs[0].clone()),
            &tracker,
            &chat,
        );
        assert_eq!(direct[0]["kind"], "sub_agent");
        assert_eq!(direct[0]["sub_agent"], "a");
        assert_eq!(direct[0]["status"], "running");
        // The main agent's own: no owner, in the turn it began in.
        assert!(direct[0].get("owner").is_none());
        assert_eq!(direct[0]["turn_id"], "turn");
        // The run is a turn of the sub-agent's.
        assert_eq!(direct[1]["kind"], "turn");
        assert_eq!(
            (direct[1]["owner"].as_str(), direct[1]["turn_id"].as_str()),
            (Some("a"), Some("a:run-1"))
        );
        assert_eq!(direct[1]["outcome"], "active");

        // A nested sub-agent's row is its parent's, in the run of the parent it began in.
        let nested = view_of(
            &ChatItem::SubAgentRun(inner.runs[0].clone()),
            &tracker,
            &chat,
        );
        assert_eq!(nested[0]["owner"], "a");
        assert_eq!(nested[0]["turn_id"], "a:run-1");
        assert_eq!(nested[1]["owner"], "b");
        assert_eq!(nested[1]["outcome"], "completed");
        assert_eq!(nested.len(), 2, "a finished run has no failure marker");
    }

    #[test]
    fn a_resumed_sub_agent_has_one_row_for_each_run() {
        let chat = claude_chat(None);
        let record = sub_agent_record(
            "a",
            None,
            json!({"description": "Check coverage"}),
            vec![
                sub_agent_run("a", 1, 10, ChatSubAgentState::Lost),
                sub_agent_run("a", 2, 30, ChatSubAgentState::Running),
            ],
        );
        let tracker = Tracker::from_snapshot(&[], std::slice::from_ref(&record));
        let rows: Vec<_> = record
            .runs
            .iter()
            .map(|run| view_of(&ChatItem::SubAgentRun(run.clone()), &tracker, &chat))
            .collect();
        assert_eq!(rows[0][0]["id"], "a:row-1");
        assert_eq!(
            (rows[0][0]["run"].as_i64(), rows[0][0]["status"].as_str()),
            (Some(1), Some("lost"))
        );
        assert_eq!(rows[1][0]["id"], "a:row-2");
        assert_eq!(rows[1][1]["turn_id"], "a:run-2");
        let views = tracker.sub_agent_views(&chat, &ChatLive::idle());
        assert_eq!((views[0].runs, views[0].status), (2, "running"));
    }

    #[test]
    fn a_failed_run_says_so_and_a_stopped_one_says_who_stopped_it() {
        let chat = claude_chat(None);
        let mut failed = sub_agent_run("a", 1, 10, ChatSubAgentState::Failed);
        failed.detail = Some("the model's response hit its output limit".to_owned());
        let mut stopped = sub_agent_run("b", 1, 20, ChatSubAgentState::Stopped);
        stopped.stopped_by = Some(ChatSubAgentStopper::Ticketd);
        stopped.stop_reason = Some("turned_off".to_owned());
        let records = [
            sub_agent_record("a", None, json!({}), vec![failed.clone()]),
            sub_agent_record("b", None, json!({}), vec![stopped.clone()]),
        ];
        let tracker = Tracker::from_snapshot(&[], &records);
        let failure = view_of(&ChatItem::SubAgentRun(failed), &tracker, &chat);
        assert_eq!(failure[2]["kind"], "marker");
        assert_eq!(failure[2]["reason"], "failed");
        assert_eq!(failure[2]["owner"], "a");
        assert_eq!(
            failure[2]["message"],
            "Claude Code ended it with an error: the model's response hit its output limit"
        );
        let stop = view_of(&ChatItem::SubAgentRun(stopped), &tracker, &chat);
        assert_eq!(stop[0]["stopped_by"], "ticketd");
        assert_eq!(stop[0]["stop_reason"], "turned_off");
        assert!(stop[0].get("detail").is_none());
        assert_eq!(stop.len(), 2);
    }

    #[test]
    fn sub_agent_views_expose_failure_detail_and_last_complete_answer() {
        use ticketd_core::{ChatMessage, ChatRole};
        let chat = claude_chat(Some("turn"));
        let msg = |id: &str, position: i64, owner: ChatOwner, complete: bool, text: &str| {
            ChatItem::Message(ChatMessage {
                id: id.to_owned(),
                position,
                role: ChatRole::Assistant,
                text: text.to_owned(),
                attachments: Vec::new(),
                complete,
                turn_id: Some("turn".to_owned()),
                native_sub_agent_run_id: None,
                owner,
                queued: false,
                held: false,
                editing: false,
                requires_link_context: false,
                handover: None,
                note: None,
                attempts: Vec::new(),
                created_at: "2026-11-27T10:01:00.000Z".to_owned(),
            })
        };
        let sub_owner = |native: &str| ChatOwner::SubAgent {
            native_id: native.to_owned(),
        };

        let mut failed_old = sub_agent_run("a", 1, 10, ChatSubAgentState::Failed);
        failed_old.detail = Some("  Hit the output limit.  ".to_owned());
        let resumed_done = sub_agent_run("a", 2, 30, ChatSubAgentState::Completed);
        let done_no_msg = sub_agent_run("b", 1, 40, ChatSubAgentState::Completed);
        let mut failed_empty = sub_agent_run("c", 1, 50, ChatSubAgentState::Failed);
        failed_empty.detail = Some("   ".to_owned());
        let mut stopped = sub_agent_run("d", 1, 60, ChatSubAgentState::Stopped);
        stopped.detail = Some("ignored".to_owned());

        let records = [
            sub_agent_record(
                "a",
                None,
                json!({"description": "Find bypasses"}),
                vec![failed_old.clone(), resumed_done],
            ),
            sub_agent_record(
                "b",
                None,
                json!({"description": "Old run"}),
                vec![done_no_msg],
            ),
            sub_agent_record(
                "c",
                None,
                json!({"description": "Blank fail"}),
                vec![failed_empty],
            ),
            sub_agent_record("d", None, json!({"description": "Stopped"}), vec![stopped]),
        ];
        let items = [
            msg("m1", 15, sub_owner("a"), true, "Old run answer."),
            msg("m2", 31, sub_owner("a"), true, "First complete answer."),
            msg(
                "m3",
                32,
                sub_owner("a"),
                true,
                "Found one bypass. More details follow.",
            ),
            msg("m4", 33, sub_owner("a"), false, "Partial streaming draft."),
            msg("m5", 34, sub_owner("a"), true, "   "),
            msg("m6", 35, ChatOwner::Main, true, "Main agent reply."),
            // Completed run `b` only has an earlier message before its run started (position 40).
            msg("m7", 20, sub_owner("b"), true, "Stale earlier answer."),
            msg("m8", 55, sub_owner("c"), true, "Answer on a failed run."),
        ];
        let tracker = Tracker::from_snapshot(&items, &records);
        let views = tracker.sub_agent_views(&chat, &ChatLive::idle());

        let view_a = views.iter().find(|v| v.id == "a").expect("sub-agent a");
        assert_eq!(view_a.detail, None, "latest run of a completed");
        assert_eq!(
            view_a.result.as_deref(),
            Some("Found one bypass. More details follow.")
        );

        let old_row = view_of(&ChatItem::SubAgentRun(failed_old), &tracker, &chat);
        assert_eq!(old_row[0]["detail"], "Hit the output limit.");

        let view_b = views.iter().find(|v| v.id == "b").expect("sub-agent b");
        assert_eq!(view_b.result, None);

        let view_c = views.iter().find(|v| v.id == "c").expect("sub-agent c");
        assert_eq!(view_c.detail, None);
        assert_eq!(view_c.result, None);

        let view_d = views.iter().find(|v| v.id == "d").expect("sub-agent d");
        assert_eq!(view_d.detail, None);
        assert_eq!(view_d.result, None);

        // `include_earlier` keeps the latest complete answer across history prepends.
        let mut expanded = tracker.clone();
        expanded.include_earlier(&items, Some(10));
        let expanded_views = expanded.sub_agent_views(&chat, &ChatLive::idle());
        assert_eq!(
            expanded_views
                .iter()
                .find(|v| v.id == "a")
                .and_then(|v| v.result.as_deref()),
            Some("Found one bypass. More details follow.")
        );
    }

    /// Stop one is offered where the harness declares it and only for a sub-agent that
    /// runs now and runs in the background; a foreground one ends with its turn.
    #[test]
    fn stop_one_is_offered_only_for_a_live_background_sub_agent_of_a_harness_that_declares_it() {
        let capability = |harness: &str, background: bool, state, sub_agents: usize| {
            let chat = Chat {
                harness: harness.to_owned(),
                ..chat(None)
            };
            let mut record =
                sub_agent_record("a", None, json!({}), vec![sub_agent_run("a", 1, 10, state)]);
            record.background = background;
            let tracker = Tracker::from_snapshot(&[], std::slice::from_ref(&record));
            let mut live = ChatLive::idle();
            live.sub_agents = sub_agents;
            tracker.sub_agent_views(&chat, &live)[0].capabilities.stop
        };
        let running = ChatSubAgentState::Running;
        for harness in ["claude-code", "codex"] {
            assert!(
                capability(harness, true, running, 1),
                "{harness} background and live"
            );
            assert!(
                !capability(harness, false, running, 1),
                "{harness} foreground"
            );
            assert!(
                !capability(harness, true, ChatSubAgentState::Completed, 1),
                "{harness} finished"
            );
            assert!(
                !capability(harness, true, ChatSubAgentState::Stopped, 1),
                "{harness} stopped"
            );
            assert!(
                !capability(harness, true, ChatSubAgentState::Lost, 0),
                "{harness} lost"
            );
            // Nothing runs in the harness any more: the record is not evidence of a live one.
            assert!(!capability(harness, true, running, 0), "{harness} not live");
        }
        assert!(
            !capability("antigravity", true, running, 1),
            "Antigravity cannot stop one"
        );
    }

    #[test]
    fn a_sub_agents_step_is_its_runs_not_the_turns_and_runs_only_while_its_run_does() {
        let chat = claude_chat(Some("turn"));
        let record = sub_agent_record(
            "a",
            None,
            json!({}),
            vec![sub_agent_run("a", 1, 10, ChatSubAgentState::Running)],
        );
        let step = ChatItem::Tool(owned_by("a", "read-1", 11, ChatToolState::Running));
        let tracker =
            Tracker::from_snapshot(std::slice::from_ref(&step), std::slice::from_ref(&record));
        let shown = view_of(&step, &tracker, &chat);
        assert_eq!(shown[0]["kind"], "steps");
        assert_eq!(shown[0]["owner"], "a");
        assert_eq!(shown[0]["turn_id"], "a:run-1");
        assert_eq!(shown[0]["steps"][0]["state"], "running");

        // The parent's turn is still active, but the run has ended: the step is not running.
        let mut ended = record.clone();
        ended.runs[0] = sub_agent_run("a", 1, 10, ChatSubAgentState::Stopped);
        let tracker = Tracker::from_snapshot(std::slice::from_ref(&step), &[ended]);
        assert_eq!(
            view_of(&step, &tracker, &chat)[0]["steps"][0]["state"],
            "not_finished"
        );

        // The main agent's turn knows nothing of it: no approval, record or report reads it.
        let mut main = Tracker::default();
        main.note(&step);
        assert!(main.refolded().is_empty());
        assert!(main.dependents().is_empty());
        assert_eq!(main.sub_agent_steps("a").len(), 1);
    }

    #[test]
    fn the_call_that_started_a_sub_agent_is_told_by_its_row_and_not_as_a_step() {
        let chat = claude_chat(Some("turn"));
        let launch = |state| ChatTool {
            name: "Agent".to_owned(),
            input: json!({"description": "Check the tests"}).to_string(),
            owner: ChatOwner::Main,
            ..owned_by("", "agent-step", 5, state)
        };
        // Still running, not yet announced: nothing is shown, so nothing has to be taken back.
        let running = ChatItem::Tool(launch(ChatToolState::Running));
        assert!(
            items(
                &running,
                &chat,
                &ChatLive::idle(),
                None,
                &Tracker::default()
            )
            .is_empty()
        );
        // Announced: its row tells it, whatever the call's state.
        let record = sub_agent_record(
            "a",
            None,
            json!({}),
            vec![sub_agent_run("a", 1, 6, ChatSubAgentState::Completed)],
        );
        let done = ChatItem::Tool(launch(ChatToolState::Completed));
        let tracker = Tracker::from_snapshot(&[], &[record]);
        assert!(items(&done, &chat, &ChatLive::idle(), None, &tracker).is_empty());
        // A launch that failed and never started one is a Step: it says what went wrong.
        let failed = ChatItem::Tool(launch(ChatToolState::Failed));
        let shown = items(&failed, &chat, &ChatLive::idle(), None, &Tracker::default());
        assert_eq!(shown.len(), 1);
        // Another harness's tool of that name is its own business.
        let codex = ChatItem::Tool(launch(ChatToolState::Running));
        assert_eq!(
            items(
                &codex,
                &super::Chat {
                    harness: "codex".to_owned(),
                    ..chat
                },
                &ChatLive::idle(),
                None,
                &Tracker::default()
            )
            .len(),
            1
        );
    }

    #[test]
    fn a_sub_agents_title_type_and_model_are_worded_from_what_the_harness_said() {
        let chat = claude_chat(None);
        let said = json!({
            "description": "Find limiter bypasses\nthen report",
            "subagent_type": "Explore",
            "prompt": "Find every way past the limiter.",
            "model": "claude-haiku-5-5-20260301",
        });
        let record = sub_agent_record(
            "a",
            None,
            said,
            vec![sub_agent_run("a", 1, 10, ChatSubAgentState::Running)],
        );
        let tracker = Tracker::from_snapshot(&[], std::slice::from_ref(&record));
        // Without the session's list of models the id reads as reported.
        let view = &tracker.sub_agent_views(&chat, &ChatLive::idle())[0];
        assert_eq!(view.title, "Find limiter bypasses");
        assert_eq!(view.kind.as_deref(), Some("Explore"));
        assert_eq!(view.model.as_deref(), Some("claude-haiku-5-5-20260301"));
        assert_eq!(
            view.brief.as_ref().and_then(|brief| brief.text.as_deref()),
            Some("Find every way past the limiter.")
        );
        assert!(view.capabilities.resume && view.capabilities.brief);

        // The harness's own name for the model, when the session lists it.
        let mut live = ChatLive::idle();
        live.settings = Some(Box::new(ticketd_chat_host::LiveSettings {
            reported: ticketd_chat_host::HarnessSettings {
                model: Some(ticketd_chat_host::Setting {
                    current: None,
                    options: vec![ticketd_chat_host::SettingOption {
                        resolved: None,
                        id: "claude-haiku-5-5".to_owned(),
                        label: "Claude Haiku 5.5".to_owned(),
                        description: None,
                        is_default: false,
                        permission: None,
                        allowed: true,
                    }],
                    unchangeable: None,
                    applies_from: ticketd_chat_host::AppliesFrom::NextTurn,
                    answered_by: None,
                }),
                effort: None,
                permission: None,
            },
            changes: Vec::new(),
        }));
        assert_eq!(
            tracker.sub_agent_views(&chat, &live)[0].model.as_deref(),
            Some("Claude Haiku 5.5")
        );

        // Claude Code lists a model by its alias ("haiku") and says which model that runs;
        // a sub-agent reports the model's own id. The alias row's name is the model's name,
        // and the "default" row, which names no model, is never used for it (LC-18).
        let listed = |id: &str, label: &str, resolved: Option<&str>, is_default: bool| {
            ticketd_chat_host::SettingOption {
                id: id.to_owned(),
                label: label.to_owned(),
                description: None,
                is_default,
                resolved: resolved.map(str::to_owned),
                permission: None,
                allowed: true,
            }
        };
        let mut live = ChatLive::idle();
        live.settings = Some(Box::new(ticketd_chat_host::LiveSettings {
            reported: ticketd_chat_host::HarnessSettings {
                model: Some(ticketd_chat_host::Setting {
                    current: Some("haiku".to_owned()),
                    options: vec![
                        listed("default", "Default", Some("claude-haiku-5-5"), true),
                        listed("haiku", "Haiku 5.5", Some("claude-haiku-5-5"), false),
                    ],
                    unchangeable: None,
                    applies_from: ticketd_chat_host::AppliesFrom::NextTurn,
                    answered_by: None,
                }),
                effort: None,
                permission: None,
            },
            changes: Vec::new(),
        }));
        assert_eq!(
            tracker.sub_agent_views(&chat, &live)[0].model.as_deref(),
            Some("Haiku 5.5"),
            "the model's id, with the date its listing leaves off, reads as the listed name"
        );
        // The main agent reads the same way, from the model in effect.
        assert_eq!(super::main_agent_model(&live).as_deref(), Some("Haiku 5.5"));

        // After ticketd restarted nothing lists models: what was recorded when the
        // sub-agent started is its name, else the id as reported.
        let named = sub_agent_record(
            "n",
            None,
            json!({"model": "claude-haiku-5-5", "model_name": "Haiku 5.5"}),
            vec![sub_agent_run("n", 1, 11, ChatSubAgentState::Completed)],
        );
        let after_restart = Tracker::from_snapshot(&[], &[named]);
        let view = &after_restart.sub_agent_views(&chat, &ChatLive::idle())[0];
        assert_eq!(view.model.as_deref(), Some("Haiku 5.5"));
        assert_eq!(
            super::sub_agent_model(
                &sub_agent_record(
                    "n",
                    None,
                    json!({"model": "claude-haiku-5-5", "model_name": "Haiku 5.5"}),
                    vec![sub_agent_run("n", 1, 11, ChatSubAgentState::Completed)]
                ),
                "claude-code",
                &ChatLive::idle()
            )
            .as_deref(),
            Some("Haiku 5.5"),
            "the ticket's label says it too"
        );

        // Nothing reported: there is no model telemetry to show.
        let bare = sub_agent_record(
            "b",
            None,
            json!({}),
            vec![sub_agent_run("b", 1, 12, ChatSubAgentState::Running)],
        );
        let tracker = Tracker::from_snapshot(&[], &[bare]);
        let view = &tracker.sub_agent_views(&chat, &ChatLive::idle())[0];
        assert_eq!(view.title, "Sub-agent");
        assert_eq!(view.model, None);
        assert_eq!(view.kind, None);
        let wire = serde_json::to_value(view).unwrap();
        assert!(wire.get("model").is_none());
        assert!(wire.get("usage").is_none());
    }

    fn said_by(native: &str, id: &str, position: i64, text: &str) -> ticketd_core::ChatMessage {
        ticketd_core::ChatMessage {
            id: id.to_owned(),
            position,
            role: ticketd_core::ChatRole::Assistant,
            text: text.to_owned(),
            attachments: Vec::new(),
            complete: true,
            turn_id: Some("turn".to_owned()),
            native_sub_agent_run_id: None,
            owner: super::owner_of(native),
            queued: false,
            held: false,
            editing: false,
            requires_link_context: false,
            handover: None,
            note: None,
            attempts: Vec::new(),
            created_at: "2026-11-27T10:00:30.000Z".to_owned(),
        }
    }

    fn unconfirmed(
        id: &str,
        position: i64,
        decision: Option<ticketd_core::ChatDeliveryDecision>,
    ) -> ChatItem {
        let attempt = ticketd_core::ChatSubmissionAttempt {
            id: format!("attempt-{id}"),
            intent: ticketd_core::ChatSubmissionIntent::Steer,
            delivery: ticketd_core::ChatDelivery::Uncertain,
            turn_id: None,
            detail: None,
            decision,
            recorded_at: "2026-11-27T10:00:30.000Z".to_owned(),
        };
        ChatItem::Message(ticketd_core::ChatMessage {
            role: ticketd_core::ChatRole::User,
            owner: ChatOwner::Main,
            turn_id: None,
            attempts: vec![attempt],
            ..said_by("a", id, position, id)
        })
    }

    #[test]
    fn setting_one_message_aside_leaves_the_other_decision_offered() {
        use ticketd_core::ChatDeliveryDecision::Discarded;
        let (one, two) = (unconfirmed("one", 1, None), unconfirmed("two", 2, None));
        let mut live = Tracker::from_items(&[one.clone(), two.clone()]);
        assert_eq!(live.offered().map(|w| w.id.as_str()), Some("two"));
        // The live change names only the settled message.
        live.note(&unconfirmed("two", 2, Some(Discarded)));
        assert_eq!(live.offered().map(|w| w.id.as_str()), Some("one"));
        let fresh = Tracker::from_items(&[one.clone(), unconfirmed("two", 2, Some(Discarded))]);
        assert_eq!(live.uncertain, fresh.uncertain);
        // Replaying the old change cannot revive it, and settling the other clears the prompt.
        live.note(&unconfirmed("two", 2, Some(Discarded)));
        assert_eq!(live.offered().map(|w| w.id.as_str()), Some("one"));
        live.note(&unconfirmed("one", 1, Some(Discarded)));
        assert!(live.offered().is_none());
    }

    #[test]
    fn direct_input_projects_to_its_own_run_even_when_the_message_was_saved_before_it() {
        let mut chat = claude_chat(Some("turn"));
        chat.harness = "codex".to_owned();
        let mut direct_run = sub_agent_run("a", 2, 30, ChatSubAgentState::Running);
        direct_run.native_run_id = Some("native-direct".to_owned());
        let record = sub_agent_record(
            "a",
            None,
            json!({}),
            vec![
                sub_agent_run("a", 1, 10, ChatSubAgentState::Completed),
                direct_run,
            ],
        );
        let input = ticketd_core::ChatMessage {
            role: ticketd_core::ChatRole::User,
            turn_id: None,
            native_sub_agent_run_id: Some("native-direct".to_owned()),
            ..said_by("a", "msg", 29, "Check again.")
        };
        let item = ChatItem::Message(input);
        let tracker = Tracker::from_snapshot(std::slice::from_ref(&item), &[record]);
        assert_eq!(view_of(&item, &tracker, &chat)[0]["kind"], "user");
        assert_eq!(view_of(&item, &tracker, &chat)[0]["owner"], "a");
        assert_eq!(view_of(&item, &tracker, &chat)[0]["turn_id"], "a:run-2");
        assert!(tracker.uncertain.is_empty());
        assert!(
            !tracker.sub_agent_views(&chat, &ChatLive::idle())[0]
                .capabilities
                .direct_message
        );

        let live = ChatLive {
            running: true,
            sub_agent_direct_input: ["a".to_owned()].into(),
            ..ChatLive::idle()
        };
        assert!(
            tracker.sub_agent_views(&chat, &live)[0]
                .capabilities
                .direct_message
        );
        chat.harness = "antigravity".to_owned();
        assert!(
            !tracker.sub_agent_views(&chat, &live)[0]
                .capabilities
                .direct_message
        );
    }

    #[test]
    fn direct_input_history_shows_the_persisted_outcome_beside_the_live_run() {
        use ticketd_core::{
            ChatObservation, ChatSubAgentInputOutcome, ChatSubmissionIntent, NewChat, Workspace,
        };

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(&path).unwrap();
        let chat = workspace
            .create_chat(
                None,
                NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: "/work/chat".into(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        let owner = super::owner_of("child");
        workspace
            .record_chat_observations(
                &chat.id,
                vec![ChatObservation::SubAgentStarted {
                    native_id: "child".into(),
                    parent: None,
                    tool_id: None,
                    turn_id: None,
                    native_run_id: Some("parent-run".into()),
                    background: true,
                    payload: "{}".into(),
                }],
            )
            .unwrap();
        for (attempt, run, text) in [
            ("legacy", "legacy-run", "A message saved before the update"),
            ("direct", "person-run", "Check again"),
        ] {
            workspace
                .begin_chat_sub_agent_input(
                    &chat.id,
                    "child",
                    attempt,
                    text,
                    ChatSubmissionIntent::NewTurn,
                )
                .unwrap();
            workspace
                .settle_chat_sub_agent_input(
                    &chat.id,
                    "child",
                    attempt,
                    ChatSubAgentInputOutcome::Accepted {
                        native_run_id: run.into(),
                    },
                )
                .unwrap();
        }
        workspace
            .record_chat_observations(
                &chat.id,
                vec![ChatObservation::InteractionRequested {
                    interaction_id: "approve".into(),
                    turn_id: None,
                    owner: owner.clone(),
                    kind: ChatInteractionKind::Approval,
                    native_request_id: Some("90".into()),
                    prompt: "ls".into(),
                    reason: None,
                    tool_id: Some("check".into()),
                }],
            )
            .unwrap();
        workspace
            .settle_chat_sub_agent_input(
                &chat.id,
                "child",
                "direct",
                ChatSubAgentInputOutcome::AcceptedEnded {
                    native_run_id: "person-run".into(),
                    state: ChatSubAgentState::Failed,
                    stopped_by: None,
                    detail: Some("The check failed".into()),
                },
            )
            .unwrap();
        workspace
            .record_chat_observations(
                &chat.id,
                vec![ChatObservation::Tool {
                    tool_id: "check".into(),
                    turn_id: None,
                    owner,
                    name: "ls".into(),
                    input: r#"{"type":"commandExecution","command":"ls","status":"inProgress"}"#
                        .into(),
                    state: ChatToolState::Running,
                    output: None,
                }],
            )
            .unwrap();
        drop(workspace);
        let stored = Workspace::open(&path)
            .unwrap()
            .chat_snapshot(&chat.id, 100)
            .unwrap();
        let tracker = Tracker::from_snapshot(&stored.items, &stored.sub_agents);
        let live = ChatLive {
            activity: Activity::WaitingForYou,
            running: true,
            sub_agents: 1,
            interactions: vec![ticketd_chat_host::LiveInteraction {
                interaction_id: "approve".into(),
                kind: ticketd_chat_host::InteractionKind::Approval {
                    proposed_edits: None,
                    description: "ls".into(),
                    reason: None,
                    decisions: vec![ApprovalDecision::Allow],
                },
            }],
            ..ChatLive::idle()
        };
        assert_eq!(
            tracker.sub_agent_views(&stored.chat, &live)[0].status,
            "running"
        );
        let rows: Vec<_> = stored
            .items
            .iter()
            .flat_map(|record| items(record, &stored.chat, &live, None, &tracker))
            .map(|row| serde_json::to_value(row).unwrap())
            .collect();
        assert!(rows.iter().any(|row| row["kind"] == "user"
            && row["text"] == "Check again"
            && row["owner"] == "child"
            && row["turn_id"] == "child:run-2"));
        assert!(rows.iter().any(|row| row["kind"] == "turn"
            && row["turn_id"] == "child:run-2"
            && row["outcome"] == "failed"));
        assert!(
            !rows
                .iter()
                .any(|row| row["kind"] == "sub_agent" && row["run"] == 2)
        );
        assert!(rows.iter().any(|row| row["kind"] == "user"
            && row["text"] == "A message saved before the update"
            && row["turn_id"] == "child:native-run:legacy-run"));
        assert!(rows.iter().any(|row| row["kind"] == "request"
            && row["owner"] == "child"
            && row["turn_id"] == "child:run-1"
            && row["state"] == "pending"));
        assert!(rows.iter().any(|row| row["kind"] == "steps"
            && row["owner"] == "child"
            && row["turn_id"] == "child:run-1"
            && row["steps"][0]["awaiting"] == true));
    }

    fn report_by(native: &str, id: &str, position: i64, name: &str, input: &str) -> ChatTool {
        ChatTool {
            name: name.to_owned(),
            input: input.to_owned(),
            ..owned_by(native, id, position, ChatToolState::Completed)
        }
    }

    #[test]
    fn a_sub_agents_telemetry_counts_its_steps_and_distinct_files_and_uses_reported_tokens() {
        let chat = claude_chat(None);
        let record = sub_agent_record(
            "a",
            None,
            json!({"usage": {"total_tokens": 731}}),
            vec![sub_agent_run("a", 1, 10, ChatSubAgentState::Running)],
        );
        let first = report_by(
            "a",
            "e1",
            11,
            "Edit",
            r#"{"file_path":"/work/limiter/note.txt"}"#,
        );
        let second = report_by("a", "e2", 12, "Edit", r#"{"file_path":"note.txt"}"#);
        let third = report_by("a", "e3", 13, "Edit", r#"{"file_path":"./note.txt"}"#);
        let current = ChatTool {
            state: ChatToolState::Running,
            ..report_by("a", "r1", 14, "Read", r#"{"file_path":"src/limit.rs"}"#)
        };
        let pending_file = report_by(
            "a",
            "pending",
            15,
            ticketd_chat_host::records::FILES_RECORD_NAME,
            r#"{"files":[{"path":"pending.txt","kind":"modified","confirmed":false}]}"#,
        );
        let mut tracker = Tracker::from_snapshot(
            &[
                ChatItem::Tool(second),
                ChatItem::Tool(third),
                ChatItem::Tool(current),
                ChatItem::Tool(pending_file),
            ],
            &[record],
        );
        let live = ChatLive {
            sub_agents: 1,
            ..ChatLive::idle()
        };
        // A Step before the history is still being read: no count is better than a short one.
        tracker.steps_unread_before = Some(12);
        let waiting = &tracker.sub_agent_views(&chat, &live)[0];
        assert_eq!((waiting.steps_count, waiting.files_changed), (None, None));
        tracker.include_older_steps(
            OlderSteps::read(vec![first], &chat, &TurnHarnesses::default()),
            Some(12),
        );
        let agent = &tracker.sub_agent_views(&chat, &live)[0];
        assert_eq!(agent.current_step.as_deref(), Some("Reading src/limit.rs"));
        assert_eq!(agent.steps_count, Some(4));
        assert_eq!(agent.files_changed, Some(1));
        assert_eq!(
            serde_json::to_value(agent.usage.as_ref()).unwrap(),
            json!({"total_tokens": 731})
        );
    }

    /// Steps are read once and kept, so the count must follow a Step that ends and a Chat
    /// whose folder moves, as reading every Step again would.
    #[test]
    fn steps_read_once_count_as_steps_read_again_when_one_ends_or_the_folder_moves() {
        let mut chat = claude_chat(None);
        let record = sub_agent_record(
            "a",
            None,
            json!({}),
            vec![sub_agent_run("a", 1, 10, ChatSubAgentState::Running)],
        );
        let edit = |id: &str, position, path: &str| {
            report_by(
                "a",
                id,
                position,
                "Edit",
                &json!({ "file_path": path }).to_string(),
            )
        };
        let running = ChatTool {
            state: ChatToolState::Running,
            ..edit("e3", 13, "other.txt")
        };
        let mut tracker = Tracker::from_snapshot(
            &[
                ChatItem::Tool(edit("e2", 12, "note.txt")),
                ChatItem::Tool(running),
            ],
            &[record],
        );
        tracker.tally_steps(&chat);
        let older = OlderSteps::read(
            vec![edit("e1", 11, "/work/limiter/note.txt")],
            &chat,
            &TurnHarnesses::default(),
        );
        tracker.include_older_steps(older, Some(12));
        let counts = |tracker: &Tracker, chat: &Chat| {
            let live = ChatLive::idle();
            let read_again = {
                let agent = &tracker.sub_agent_views(chat, &live)[0];
                (agent.steps_count, agent.files_changed)
            };
            let mut unread = tracker.clone();
            unread.step_tallies.clear();
            let agent = &unread.sub_agent_views(chat, &live)[0];
            assert_eq!(read_again, (agent.steps_count, agent.files_changed));
            read_again
        };
        tracker.tally_steps(&chat);
        assert_eq!(
            tracker.step_tallies.len(),
            2,
            "the running Step is not kept"
        );
        assert_eq!(counts(&tracker, &chat), (Some(3), Some(1)));

        tracker.note(&ChatItem::Tool(edit("e3", 13, "other.txt")));
        tracker.tally_steps(&chat);
        assert_eq!(counts(&tracker, &chat), (Some(3), Some(2)));

        // The absolute path no longer names a file of the Chat's folder.
        chat.execution_folder = "/work/moved".to_owned();
        tracker.tally_steps(&chat);
        assert_eq!(counts(&tracker, &chat), (Some(3), Some(3)));
    }

    /// A workspace keeps one of these for every Chat, so it holds no text a row never says.
    #[test]
    fn a_tracker_kept_for_a_row_holds_only_the_step_a_request_waits_on() {
        let finished = |id: &str, position| ChatTool {
            output: Some("a long log".to_owned()),
            ..report_by("a", id, position, "Bash", r#"{"command":"cargo test"}"#)
        };
        let waiting = ChatInteraction {
            tool_id: Some("asked".to_owned()),
            ..pending_approval("codex").2
        };
        let mut tracker = Tracker::from_snapshot(
            &[
                ChatItem::Tool(finished("plain", 11)),
                ChatItem::Tool(finished("asked", 12)),
                ChatItem::Interaction(waiting),
            ],
            &[],
        );
        tracker.release_for_row();
        let held = |id: &str| {
            let tool = tracker.tool(id).unwrap();
            (tool.input.is_empty(), tool.output.is_none())
        };
        assert_eq!(held("plain"), (true, true));
        assert_eq!(held("asked"), (false, true));
    }

    #[test]
    fn repeated_sub_agent_views_read_only_the_step_that_changed() {
        let chat = claude_chat(None);
        let record = sub_agent_record(
            "a",
            None,
            json!({}),
            vec![sub_agent_run("a", 1, 10, ChatSubAgentState::Running)],
        );
        let edit = |id: &str, position, path: &str| {
            report_by(
                "a",
                id,
                position,
                "Edit",
                &json!({ "file_path": path }).to_string(),
            )
        };
        let running = ChatTool {
            state: ChatToolState::Running,
            ..edit("e4", 14, "d.txt")
        };
        let mut tracker = Tracker::from_snapshot(
            &[
                ChatItem::Tool(edit("e1", 11, "a.txt")),
                ChatItem::Tool(edit("e2", 12, "b.txt")),
                ChatItem::Tool(edit("e3", 13, "c.txt")),
                ChatItem::Tool(running),
            ],
            &[record],
        );
        let live = ChatLive::idle();
        let _ = super::take_step_tally_reads();
        tracker.tally_steps(&chat);
        let _ = tracker.sub_agent_views(&chat, &live);
        assert_eq!(
            super::take_step_tally_reads(),
            4,
            "initial pass reads the 3 finished Steps and 1 running Step"
        );

        // A second read with no finished Step changed must not re-read the 3 finished Steps.
        tracker.tally_steps(&chat);
        let _ = tracker.sub_agent_views(&chat, &live);
        assert_eq!(
            super::take_step_tally_reads(),
            1,
            "only the single running Step should be read again"
        );

        // Finishing the 1 running Step reads only that Step, not all 4.
        tracker.note(&ChatItem::Tool(edit("e4", 14, "d.txt")));
        let _ = super::take_step_tally_reads();
        tracker.tally_steps(&chat);
        let _ = tracker.sub_agent_views(&chat, &live);
        assert_eq!(
            super::take_step_tally_reads(),
            1,
            "only the newly finished Step should be read"
        );

        // Once all Steps are finished and tallied, repeated views read zero Steps.
        tracker.tally_steps(&chat);
        let _ = tracker.sub_agent_views(&chat, &live);
        assert_eq!(
            super::take_step_tally_reads(),
            0,
            "no finished Step should be read again"
        );
    }

    #[test]
    fn a_sub_agent_exposes_its_own_files_and_differing_folder() {
        let codex = chat(None);
        let record = sub_agent_record(
            "cx",
            None,
            json!({"usage": {"total_tokens": 120}}),
            vec![sub_agent_run("cx", 1, 10, ChatSubAgentState::Completed)],
        );
        let file_change = report_by(
            "cx",
            "fc1",
            11,
            "Edit src/a.rs, src/b.rs",
            &json!({
                "type": "fileChange",
                "status": "completed",
                "changes": [
                    {
                        "path": "/work/limiter/src/a.rs",
                        "kind": {"type": "update"},
                        "diff": "@@ -1 +1,2 @@\n-old\n+new\n+more\n"
                    },
                    {
                        "path": "src/b.rs",
                        "kind": {"type": "add"},
                        "diff": "hello\n"
                    }
                ]
            })
            .to_string(),
        );
        let multi_edit = report_by(
            "cx",
            "fc2",
            12,
            "Edit src/c.rs, src/d.rs",
            &json!({
                "type": "fileChange",
                "status": "completed",
                "changes": [
                    {"path": "src/c.rs", "kind": {"type": "update"}, "diff": "@@ -1 +1 @@\n-a\n+b\n"},
                    {"path": "src/d.rs", "kind": {"type": "update"}, "diff": "@@ -1 +1 @@\n-c\n+d\n"}
                ]
            })
            .to_string(),
        );
        let legacy_edit = report_by("cx", "fc3", 13, "Edit src/e.rs, src/f.rs", "{}");
        let same_cwd = report_by(
            "cx",
            "cmd1",
            14,
            "cargo test",
            &json!({
                "type": "commandExecution",
                "command": "cargo test",
                "cwd": "/work/limiter/"
            })
            .to_string(),
        );
        let pending_file = report_by(
            "cx",
            "fr1",
            15,
            ticketd_chat_host::records::FILES_RECORD_NAME,
            r#"{"files":[{"path":"src/a.rs","kind":"modified","added_lines":10,"removed_lines":3,"confirmed":true},{"path":"pending.txt","kind":"modified","confirmed":false}]}"#,
        );
        let live = ChatLive::idle();

        let same_tracker = Tracker::from_snapshot(
            &[
                ChatItem::Tool(pending_file.clone()),
                ChatItem::Tool(legacy_edit.clone()),
                ChatItem::Tool(multi_edit.clone()),
                ChatItem::Tool(file_change.clone()),
                ChatItem::Tool(same_cwd),
            ],
            std::slice::from_ref(&record),
        );
        let agent = &same_tracker.sub_agent_views(&codex, &live)[0];
        assert_eq!(agent.folder, None);
        assert_eq!(agent.files_changed, Some(6));
        let paths: Vec<_> = agent
            .files
            .iter()
            .map(|f| {
                (
                    f.path.as_str(),
                    f.open_path.as_str(),
                    f.kind.as_str(),
                    f.added_lines,
                    f.removed_lines,
                    f.confirmed,
                )
            })
            .collect();
        assert_eq!(
            paths,
            vec![
                (
                    "src/a.rs",
                    "/work/limiter/src/a.rs",
                    "modified",
                    Some(10),
                    Some(3),
                    true,
                ),
                (
                    "src/b.rs",
                    "/work/limiter/src/b.rs",
                    "added",
                    Some(1),
                    Some(0),
                    true,
                ),
                (
                    "src/c.rs",
                    "/work/limiter/src/c.rs",
                    "modified",
                    None,
                    None,
                    true,
                ),
                (
                    "src/d.rs",
                    "/work/limiter/src/d.rs",
                    "modified",
                    None,
                    None,
                    true,
                ),
                (
                    "src/e.rs",
                    "/work/limiter/src/e.rs",
                    "modified",
                    None,
                    None,
                    true,
                ),
                (
                    "src/f.rs",
                    "/work/limiter/src/f.rs",
                    "modified",
                    None,
                    None,
                    true,
                ),
                (
                    "pending.txt",
                    "/work/limiter/pending.txt",
                    "modified",
                    None,
                    None,
                    false,
                ),
            ]
        );

        let other_cwd = report_by(
            "cx",
            "cmd2",
            16,
            "cargo test",
            &json!({
                "type": "commandExecution",
                "command": "cargo test",
                "cwd": "/work/wt-sub"
            })
            .to_string(),
        );
        let edit_no_cwd = report_by("cx", "fc4", 17, "Edit src/e.rs", "{}");
        let diff_tracker = Tracker::from_snapshot(
            &[
                ChatItem::Tool(file_change),
                ChatItem::Tool(other_cwd.clone()),
                ChatItem::Tool(edit_no_cwd.clone()),
            ],
            std::slice::from_ref(&record),
        );
        assert_eq!(
            diff_tracker.sub_agent_views(&codex, &live)[0]
                .folder
                .as_deref(),
            Some("/work/wt-sub")
        );

        let back_cwd = report_by(
            "cx",
            "cmd3",
            18,
            "cargo test",
            &json!({
                "type": "commandExecution",
                "command": "cargo test",
                "cwd": "/work/limiter"
            })
            .to_string(),
        );
        let back_tracker = Tracker::from_snapshot(
            &[
                ChatItem::Tool(other_cwd),
                ChatItem::Tool(edit_no_cwd),
                ChatItem::Tool(back_cwd),
            ],
            &[record],
        );
        assert_eq!(back_tracker.sub_agent_views(&codex, &live)[0].folder, None);
    }

    #[test]
    fn a_sub_agents_words_reasoning_and_files_are_its_runs_and_not_the_main_agents() {
        let chat = claude_chat(Some("turn"));
        let record = sub_agent_record(
            "a",
            None,
            json!({"description": "Check the limit"}),
            vec![
                sub_agent_run("a", 1, 10, ChatSubAgentState::Completed),
                sub_agent_run("a", 2, 30, ChatSubAgentState::Running),
            ],
        );
        let mut tracker = Tracker::from_snapshot(&[], &[record]);
        let words = ChatItem::Message(said_by("a", "m1", 12, "Looking at the limiter."));
        tracker.note(&words);
        let later = ChatItem::Message(said_by("a", "m2", 32, "Resumed."));
        tracker.note(&later);
        // Each belongs to the run it was said in, as the sub-agent's own, complete.
        let first = view_of(&words, &tracker, &chat);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0]["kind"], "response");
        assert_eq!(first[0]["owner"], "a");
        assert_eq!(first[0]["turn_id"], "a:run-1");
        assert_eq!(first[0]["state"], "complete");
        assert_eq!(view_of(&later, &tracker, &chat)[0]["turn_id"], "a:run-2");
        // The main agent's last response is its own.
        assert_eq!(tracker.last_response, None);

        // Reasoning runs while its run does; the files of a run that ended have ended.
        let thinking = ChatItem::Tool(ChatTool {
            state: ChatToolState::Running,
            ..report_by(
                "a",
                "r1",
                32,
                "ticketd reasoning",
                r#"{"running":true,"started_at":1,"ended_at":null,"text":"Check the tests.","heading":null}"#,
            )
        });
        tracker.note(&thinking);
        let shown = view_of(&thinking, &tracker, &chat);
        assert_eq!(
            (
                shown[0]["kind"].as_str(),
                shown[0]["state"].as_str(),
                shown[0]["owner"].as_str(),
                shown[0]["turn_id"].as_str()
            ),
            (
                Some("reasoning"),
                Some("running"),
                Some("a"),
                Some("a:run-2")
            )
        );
        let files = ChatItem::Tool(report_by(
            "a",
            "f1",
            14,
            "ticketd files",
            r#"{"files":[{"path":"/work/limiter/note.txt","kind":"added","from":null,"added_lines":1,"removed_lines":0,"confirmed":true}]}"#,
        ));
        tracker.note(&files);
        let shown = view_of(&files, &tracker, &chat);
        assert_eq!(
            (
                shown[0]["kind"].as_str(),
                shown[0]["state"].as_str(),
                shown[0]["turn_id"].as_str()
            ),
            (Some("files"), Some("ended"), Some("a:run-1"))
        );
        assert_eq!(shown[0]["files"][0]["path"], "note.txt");
        assert_eq!(shown[0]["files"][0]["open_path"], "/work/limiter/note.txt");
        assert_eq!(tracker.files_changed(), None, "not the turn's files");
    }

    #[test]
    fn the_records_a_sub_agent_changed_are_its_runs_and_not_the_turns() {
        let chat = claude_chat(None);
        let record = sub_agent_record(
            "a",
            None,
            json!({}),
            vec![sub_agent_run("a", 1, 10, ChatSubAgentState::Completed)],
        );
        let mut tracker = Tracker::from_snapshot(&[], &[record]);
        let status =
            r#"[{"kind":"status","reference":"T-12","title":"Demo","from":"Todo","to":"Done"}]"#;
        let changed = ChatItem::Tool(report_by(
            "a",
            "c1",
            12,
            ticketd_chat_host::AGENT_CHANGES_RECORD_NAME,
            status,
        ));
        tracker.note(&changed);
        let shown = view_of(&changed, &tracker, &chat);
        assert_eq!(
            (
                shown[0]["kind"].as_str(),
                shown[0]["owner"].as_str(),
                shown[0]["turn_id"].as_str()
            ),
            (Some("records"), Some("a"), Some("a:run-1"))
        );
        assert_eq!(shown[0]["net"].as_array().map(Vec::len), Some(1));
        assert!(tracker.first_change().is_none(), "not the turn's records");
    }

    /// Each harness declares what it reports of a sub-agent, and the view offers exactly
    /// that: messages, reasoning and the model are three separate things (ADR 0022).
    #[test]
    fn a_sub_agent_view_offers_what_its_harness_declares_of_messages_reasoning_and_model() {
        let said = json!({"description": "Find limiter bypasses", "model": "model-a"});
        let seen = |harness: &str| {
            let chat = Chat {
                harness: harness.to_owned(),
                ..chat(None)
            };
            let record = sub_agent_record(
                "a",
                None,
                said.clone(),
                vec![sub_agent_run("a", 1, 10, ChatSubAgentState::Running)],
            );
            let tracker = Tracker::from_snapshot(&[], std::slice::from_ref(&record));
            let view = tracker.sub_agent_views(&chat, &ChatLive::idle()).remove(0);
            (
                view.capabilities.text,
                view.capabilities.reasoning,
                view.capabilities.model,
                view.model,
            )
        };
        // Claude Code reports all three; Codex reports a child's messages and model but not
        // its reasoning; Antigravity reports all three.
        assert_eq!(
            seen("claude-code"),
            (true, true, true, Some("model-a".into()))
        );
        assert_eq!(seen("codex"), (true, false, true, Some("model-a".into())));
        assert_eq!(
            seen("antigravity"),
            (true, true, true, Some("model-a".into()))
        );
    }

    #[test]
    fn a_codex_sub_agent_has_its_name_and_model_and_no_brief() {
        let chat = chat(None);
        let said = json!({
            "description": "Refund calls",
            "agentPath": "/root/refund_calls",
            "model": "gpt-test",
            "reasoningEffort": "low",
            // A v1 spawn call names its prompt; the descriptor says Codex reports no brief.
            "prompt": "Update the refund calls.",
        });
        let record = sub_agent_record(
            "thr-a",
            None,
            said,
            vec![sub_agent_run("thr-a", 1, 10, ChatSubAgentState::Running)],
        );
        let tracker = Tracker::from_snapshot(&[], std::slice::from_ref(&record));
        let view = &tracker.sub_agent_views(&chat, &ChatLive::idle())[0];
        assert_eq!(view.title, "Refund calls");
        assert_eq!(view.kind, None);
        assert_eq!(view.model.as_deref(), Some("gpt-test"));
        assert!(!view.capabilities.brief && view.capabilities.text && view.capabilities.end);
        assert!(!view.capabilities.resume);
        let brief = view.brief.as_ref().expect("a brief entry for its source");
        assert_eq!((brief.text.as_deref(), brief.source), (None, "main_agent"));
    }

    #[test]
    fn what_a_sub_agent_said_is_a_response_of_its_own_run() {
        let chat = chat(None);
        let record = sub_agent_record(
            "a",
            None,
            json!({}),
            vec![
                sub_agent_run("a", 1, 10, ChatSubAgentState::Completed),
                sub_agent_run("a", 2, 20, ChatSubAgentState::Running),
            ],
        );
        let said =
            |id: &str, position, text: &str| ChatItem::Message(said_by("a", id, position, text));
        let first = said("m1", 11, "The first findings.");
        let second = said("m2", 21, "More findings.");
        let tracker = Tracker::from_snapshot(
            &[first.clone(), second.clone()],
            std::slice::from_ref(&record),
        );
        let shown = |item: &ChatItem| view_of(item, &tracker, &chat);
        let (one, two) = (shown(&first), shown(&second));
        assert_eq!(one.len(), 1);
        assert_eq!(one[0]["kind"], "response");
        assert_eq!(one[0]["text"], "The first findings.");
        assert_eq!(one[0]["state"], "complete");
        assert_eq!(
            (one[0]["owner"].as_str(), one[0]["turn_id"].as_str()),
            (Some("a"), Some("a:run-1"))
        );
        // A resumed sub-agent's words belong to the run they were written in.
        assert_eq!(two[0]["turn_id"], "a:run-2");
        // The main agent's last response and everything it keeps stay its own.
        let mut main = Tracker::default();
        main.note(&first);
        assert_eq!(main.last_response, None);
        assert!(main.dependents().is_empty());
    }

    /// The stored history of the nested fixture (the chat host's test writes it) and the view
    /// built from it, which the interface's tests parse with its own schemas
    /// (`sub-agent-host-view.test.ts`). Regenerated only with
    /// `TICKETD_UPDATE_VIEW_FIXTURES=1`.
    const STORED: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../crates/ticketd-chat-host/tests/fixtures/claude/sub_agent_nested.stored.json"
    );
    const STORED_MESSAGES: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../crates/ticketd-chat-host/tests/fixtures/claude/sub_agent_messages.stored.json"
    );
    const VIEW_MESSAGES: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../src/features/chats/claude-sub-agent-messages-view.json"
    );
    const CODEX_STORED: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../crates/ticketd-chat-host/tests/fixtures/codex/sub_agent_nested.stored.json"
    );
    const CODEX_VIEW: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../src/features/chats/codex-sub-agent-view.json"
    );
    const AGY_STORED: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../crates/ticketd-chat-host/tests/fixtures/antigravity/sub_agent.stored.json"
    );
    const AGY_VIEW: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../src/features/chats/antigravity-sub-agent-view.json"
    );
    const VIEW: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../src/features/chats/claude-sub-agent-view.json"
    );

    /// The view of the stored history at `stored`, compared with the file at `view` (or
    /// written to it when asked). Returns what was built, to say what it holds.
    fn pinned_view(
        stored: &str,
        view: &str,
    ) -> (ticketd_core::ChatSnapshot, super::ChatState, Vec<Item>) {
        let stored: ticketd_core::ChatSnapshot =
            serde_json::from_str(&std::fs::read_to_string(stored).expect("the stored history"))
                .expect("the stored history reads");
        let tracker = Tracker::from_snapshot(&stored.items, &stored.sub_agents);
        let live = ChatLive::idle();
        let state = super::chat_state(&stored.chat, &live, &tracker, &Surroundings::default());
        let rows: Vec<Item> = stored
            .items
            .iter()
            .flat_map(|record| items(record, &stored.chat, &live, None, &tracker))
            .collect();
        let built = serde_json::to_string_pretty(&json!({
            "chat": state,
            "items": rows,
            "cursor": 0,
        }))
        .unwrap();
        if std::env::var_os("TICKETD_UPDATE_VIEW_FIXTURES").is_some() {
            std::fs::write(view, format!("{built}\n")).expect("the view is written");
        }
        let kept = std::fs::read_to_string(view).expect(
            "the view; regenerate it with TICKETD_UPDATE_VIEW_FIXTURES=1 cargo test -p ticketd-desktop --lib chat_view",
        );
        assert!(
            kept.trim_end() == built,
            "the view changed; if that is intended, regenerate {view} with TICKETD_UPDATE_VIEW_FIXTURES=1"
        );
        (stored, state, rows)
    }

    #[test]
    fn the_view_of_a_nested_sub_agent_is_the_contract_the_interface_parses() {
        let (_, state, rows) = pinned_view(STORED, VIEW);

        // What the contract says of it, in words: the parent's turn holds one row and none of
        // the sub-agents' own Steps; each sub-agent owns its run's items.
        let kind_of =
            |value: &serde_json::Value| value["kind"].as_str().unwrap_or_default().to_owned();
        let all: Vec<serde_json::Value> = rows
            .iter()
            .map(|row| serde_json::to_value(row).unwrap())
            .collect();
        let main: Vec<&serde_json::Value> = all
            .iter()
            .filter(|row| row.get("owner").is_none())
            .collect();
        assert_eq!(
            main.iter()
                .filter(|row| kind_of(row) == "sub_agent")
                .count(),
            1
        );
        assert!(
            main.iter()
                .filter(|row| kind_of(row) == "steps")
                .all(|row| row["steps"][0]["kind"] != "read"),
            "a sub-agent's Read is in the main transcript"
        );
        assert_eq!(state.sub_agents.len(), 2);
    }

    /// What the host sends of a Claude Chat whose background sub-agents work after the main
    /// agent's turn ended, in four moments: the host's stored history of each
    /// (`sub_agent_background_*.stored.json`, written by the host's tests) and the live state
    /// it has then. The files are what `sub-agent-background-view.test.ts` parses, and what
    /// the screens are compared with the design's boards from. Regenerated only with
    /// `TICKETD_UPDATE_VIEW_FIXTURES=1`.
    #[test]
    fn the_views_of_background_sub_agents_are_the_contract_the_interface_parses() {
        let moments: [(&str, usize); 6] = [
            ("working", 2),
            ("one", 1),
            ("done", 0),
            ("stopped", 0),
            ("in_turn", 2),
            ("stop_one", 1),
        ];
        for (name, running) in moments {
            let stored_file = format!(
                "{}/../../../crates/ticketd-chat-host/tests/fixtures/claude/sub_agent_background_{name}.stored.json",
                env!("CARGO_MANIFEST_DIR")
            );
            let view_file = format!(
                "{}/../src/features/chats/claude-background-{name}-view.json",
                env!("CARGO_MANIFEST_DIR")
            );
            let stored: ticketd_core::ChatSnapshot =
                serde_json::from_str(&std::fs::read_to_string(&stored_file).expect("stored"))
                    .expect("the stored history reads");
            let tracker = Tracker::from_snapshot(&stored.items, &stored.sub_agents);
            let live = ChatLive {
                activity: if running > 0 {
                    Activity::Working
                } else {
                    Activity::Idle
                },
                running: running > 0,
                sub_agents: running,
                ..ChatLive::idle()
            };
            let state = super::chat_state(&stored.chat, &live, &tracker, &Surroundings::default());
            let rows: Vec<Item> = stored
                .items
                .iter()
                .flat_map(|record| items(record, &stored.chat, &live, None, &tracker))
                .collect();
            let view = serde_json::to_string_pretty(&json!({
                "chat": state,
                "items": rows,
                "cursor": 0,
            }))
            .unwrap();
            if std::env::var_os("TICKETD_UPDATE_VIEW_FIXTURES").is_some() {
                std::fs::write(&view_file, format!("{view}\n")).expect("the view is written");
            }
            let kept = std::fs::read_to_string(&view_file).expect(
                "the view; regenerate it with TICKETD_UPDATE_VIEW_FIXTURES=1 cargo test -p ticketd-desktop --lib chat_view",
            );
            assert!(
                kept.trim_end() == view,
                "the view changed; if that is intended, regenerate {view_file} with TICKETD_UPDATE_VIEW_FIXTURES=1"
            );
            // The words around the view, from the host's own status.
            let summary = super::summary(&stored.chat, &live, &tracker, &Surroundings::default());
            let line = summary.status.line();
            match name {
                "working" | "in_turn" => assert_eq!(line, "Working · 2 sub-agents"),
                "one" | "stop_one" => assert_eq!(line, "Working · 1 sub-agent"),
                "stopped" => assert_eq!(line, "You stopped 2 sub-agents"),
                _ => assert!(line.starts_with("Done"), "{line}"),
            }
            // While the turn that started them still runs, it is the turn that works.
            let no_turn = (running > 0 && name != "in_turn").then_some(false);
            assert_eq!(state.turn_running, no_turn, "{name}");
            // SubAgentView exposes background so the UI keeps "Working for…" while background sub-agents run in-turn.
            let backgrounds: Vec<bool> = state
                .sub_agents
                .iter()
                .map(|agent| agent.background)
                .collect();
            assert_eq!(backgrounds, vec![true, true, true], "{name}");
        }
    }

    /// The background tasks of a Claude Chat as the host stores them (`background_command_*.stored.json`,
    /// written by the host's tests: a finite command and a monitor the main agent started and left
    /// running), read into the views the interface parses.
    #[test]
    fn the_views_of_claude_background_tasks_are_built_from_the_hosts_stored_history() {
        for (name, state) in [("running", "running"), ("ended", "")] {
            let stored_file = format!(
                "{}/../../../crates/ticketd-chat-host/tests/fixtures/claude/background_command_{name}.stored.json",
                env!("CARGO_MANIFEST_DIR")
            );
            let stored: ticketd_core::ChatSnapshot =
                serde_json::from_str(&std::fs::read_to_string(&stored_file).expect("stored"))
                    .expect("the stored history reads");
            let tracker = Tracker::from_snapshot(&stored.items, &stored.sub_agents)
                .with_background_tasks(&stored.background_tasks);
            let views = tracker.background_task_views(&stored.chat);
            let kinds: Vec<_> = views
                .iter()
                .map(|view| (view.native_id.as_str(), view.kind))
                .collect();
            assert_eq!(kinds, [("bg-1", "command"), ("mon-1", "monitor")], "{name}");
            for view in &views {
                assert_eq!(view.owner, None);
                assert!(
                    view.stoppable == (view.state == "running"),
                    "{name} {view:?}"
                );
            }
            if name == "running" {
                assert!(views.iter().all(|view| view.state == state));
            } else {
                let states: Vec<_> = views.iter().map(|view| view.state).collect();
                assert_eq!(states, ["completed", "stopped"]);
                assert_eq!(views[0].output_file.as_deref(), Some("/work/chat-1/.out"));
                assert_eq!(views[0].output_source, "file");
            }
        }
    }

    /// A held permission change makes steering unavailable, yet a steer already running
    /// keeps what it does, so its caption still says whether it switches tools.
    #[test]
    fn a_held_permission_change_keeps_what_a_running_steer_does() {
        let stored_file = format!(
            "{}/../../../crates/ticketd-chat-host/tests/fixtures/claude/sub_agent_restart_sent.stored.json",
            env!("CARGO_MANIFEST_DIR")
        );
        let stored: ticketd_core::ChatSnapshot =
            serde_json::from_str(&std::fs::read_to_string(&stored_file).expect("stored"))
                .expect("the stored history reads");
        let tracker = Tracker::from_snapshot(&stored.items, &stored.sub_agents);
        let live = ChatLive {
            activity: Activity::Working,
            running: true,
            steering: None,
            steering_interrupts_tools: true,
            ..ChatLive::idle()
        };
        let state = super::chat_state(&stored.chat, &live, &tracker, &Surroundings::default());
        assert!(!state.steering.available);
        assert!(state.steering.interrupts_tools);
    }

    /// What the host sends of a Claude Chat after ticketd restarted with background
    /// sub-agents running, and after the person's next message: the host's stored history
    /// of each (`sub_agent_restart*.stored.json`, written by the host's tests) and the live
    /// state it has then. Regenerated only with `TICKETD_UPDATE_VIEW_FIXTURES=1`.
    #[test]
    fn the_views_after_a_restart_are_the_contract_the_interface_parses() {
        for (name, working) in [("restart", false), ("restart_sent", true)] {
            let stored_file = format!(
                "{}/../../../crates/ticketd-chat-host/tests/fixtures/claude/sub_agent_{name}.stored.json",
                env!("CARGO_MANIFEST_DIR")
            );
            let view_file = format!(
                "{}/../src/features/chats/claude-{name}-view.json",
                env!("CARGO_MANIFEST_DIR")
            );
            let stored: ticketd_core::ChatSnapshot =
                serde_json::from_str(&std::fs::read_to_string(&stored_file).expect("stored"))
                    .expect("the stored history reads");
            let tracker = Tracker::from_snapshot(&stored.items, &stored.sub_agents);
            let live = ChatLive {
                activity: if working {
                    Activity::Working
                } else {
                    Activity::Idle
                },
                running: working,
                // Claude Code takes a message into the turn that runs.
                steering: working.then_some(ticketd_chat_host::SteeringBehavior {
                    interrupts_tools: false,
                }),
                sub_agents: if working { 2 } else { 0 },
                ..ChatLive::idle()
            };
            let state = super::chat_state(&stored.chat, &live, &tracker, &Surroundings::default());
            let rows: Vec<Item> = stored
                .items
                .iter()
                .flat_map(|record| items(record, &stored.chat, &live, None, &tracker))
                .collect();
            let view = serde_json::to_string_pretty(&json!({
                "chat": state,
                "items": rows,
                "cursor": 0,
            }))
            .unwrap();
            if std::env::var_os("TICKETD_UPDATE_VIEW_FIXTURES").is_some() {
                std::fs::write(&view_file, format!("{view}\n")).expect("the view is written");
            }
            let kept = std::fs::read_to_string(&view_file).expect(
                "the view; regenerate it with TICKETD_UPDATE_VIEW_FIXTURES=1 cargo test -p ticketd-desktop --lib chat_view",
            );
            assert!(
                kept.trim_end() == view,
                "the view changed; if that is intended, regenerate {view_file} with TICKETD_UPDATE_VIEW_FIXTURES=1"
            );
            let summary = super::summary(&stored.chat, &live, &tracker, &Surroundings::default());
            if working {
                assert!(state.restart_notice.is_none());
                assert_eq!(summary.status.line(), "Working · 2 sub-agents");
                let noted = rows.iter().any(|row| {
                    serde_json::to_value(row).unwrap()["note"]["kind"] == "lost_sub_agents"
                });
                assert!(noted, "the message that carried the note shows it");
            } else {
                let held = state.restart_notice.expect("the notice is held");
                assert_eq!((held.sub_agents.len(), held.resume), (2, true));
                assert_eq!(summary.status.line(), "2 sub-agents lost contact");
            }
        }
    }

    /// What the host sends of a Codex Chat right after ticketd woke the main agent for the
    /// sub-agent that finished first, while the other still runs: the host's stored history
    /// (`sub_agent_wake.stored.json`, written by its test) and the live state it has then.
    /// The file is what `codex-wake-view.test.ts` parses and the board is compared with.
    /// Regenerated only with `TICKETD_UPDATE_VIEW_FIXTURES=1`.
    #[test]
    fn the_view_of_a_wake_ticketd_sent_is_the_contract_the_interface_parses() {
        let stored_file = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../crates/ticketd-chat-host/tests/fixtures/codex/sub_agent_wake.stored.json"
        );
        let view_file = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../src/features/chats/codex-wake-view.json"
        );
        let stored: ticketd_core::ChatSnapshot =
            serde_json::from_str(&std::fs::read_to_string(stored_file).expect("stored"))
                .expect("the stored history reads");
        let tracker = Tracker::from_snapshot(&stored.items, &stored.sub_agents);
        let live = ChatLive {
            activity: Activity::Working,
            running: true,
            sub_agents: 1,
            ..ChatLive::idle()
        };
        let state = super::chat_state(&stored.chat, &live, &tracker, &Surroundings::default());
        let rows: Vec<Item> = stored
            .items
            .iter()
            .flat_map(|record| items(record, &stored.chat, &live, None, &tracker))
            .collect();
        let view = serde_json::to_string_pretty(&json!({
            "chat": state,
            "items": rows,
            "cursor": 0,
        }))
        .unwrap();
        if std::env::var_os("TICKETD_UPDATE_VIEW_FIXTURES").is_some() {
            std::fs::write(view_file, format!("{view}\n")).expect("the view is written");
        }
        let kept = std::fs::read_to_string(view_file).expect(
            "the view; regenerate it with TICKETD_UPDATE_VIEW_FIXTURES=1 cargo test -p ticketd-desktop --lib chat_view",
        );
        assert!(
            kept.trim_end() == view,
            "the view changed; if that is intended, regenerate {view_file} with TICKETD_UPDATE_VIEW_FIXTURES=1"
        );
        // The second turn says ticketd started it, after which sub-agent, and no message of
        // the person's stands in its place.
        let all: Vec<serde_json::Value> = rows
            .iter()
            .map(|row| serde_json::to_value(row).unwrap())
            .collect();
        let turns: Vec<&serde_json::Value> = all
            .iter()
            .filter(|row| row["kind"] == "turn" && row.get("owner").is_none())
            .collect();
        assert_eq!(turns.len(), 2);
        assert!(turns[0].get("origin").is_none());
        assert_eq!(turns[1]["origin"]["by"], "ticketd");
        assert!(turns[1]["origin"]["sub_agent"].is_string());
        assert_eq!(
            all.iter().filter(|row| row["kind"] == "user").count(),
            1,
            "the woken turn has no message of the person's"
        );
        // The Chats list keeps saying what runs.
        let summary = super::summary(&stored.chat, &live, &tracker, &Surroundings::default());
        assert_eq!(summary.status.line(), "Working · 1 sub-agent");
        assert_eq!(state.turn_running, Some(false));
    }

    /// What the host sends of a Codex Chat whose main command still runs after its turn: the
    /// host's stored history (`background_main.stored.json`, written by its test) and the live
    /// state it has then. The file is what `codex-background-task-view.test.ts` parses. The
    /// task's elapsed time is read at a fixed moment. Regenerated only with
    /// `TICKETD_UPDATE_VIEW_FIXTURES=1`.
    #[test]
    fn the_view_of_a_codex_task_is_the_contract_the_interface_parses() {
        let stored_file = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../crates/ticketd-chat-host/tests/fixtures/codex/background_main.stored.json"
        );
        let view_file = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../src/features/chats/codex-background-task-view.json"
        );
        let stored: ticketd_core::ChatSnapshot =
            serde_json::from_str(&std::fs::read_to_string(stored_file).expect("stored"))
                .expect("the stored history reads");
        assert_eq!(stored.background_tasks.len(), 1);
        let tracker = Tracker::from_snapshot(&stored.items, &stored.sub_agents)
            .with_background_tasks(&stored.background_tasks);
        let live = ChatLive {
            background_tasks: 1,
            ..ChatLive::idle()
        };
        let state = super::chat_state(&stored.chat, &live, &tracker, &Surroundings::default());
        let rows: Vec<Item> = stored
            .items
            .iter()
            .flat_map(|record| items(record, &stored.chat, &live, None, &tracker))
            .collect();
        let mut built = json!({"chat": state, "items": rows, "cursor": 0});
        let at = chrono::DateTime::parse_from_rfc3339("2026-11-27T10:01:30Z")
            .unwrap()
            .with_timezone(&chrono::Utc);
        built["chat"]["background_tasks"] = serde_json::to_value(background_task_views(
            &stored.background_tasks,
            &stored.chat,
            &stored.turn_harnesses,
            at,
        ))
        .unwrap();
        let view = serde_json::to_string_pretty(&built).unwrap();
        if std::env::var_os("TICKETD_UPDATE_VIEW_FIXTURES").is_some() {
            std::fs::write(view_file, format!("{view}\n")).expect("the view is written");
        }
        let kept = std::fs::read_to_string(view_file).expect(
            "the view; regenerate it with TICKETD_UPDATE_VIEW_FIXTURES=1 cargo test -p ticketd-desktop --lib chat_view",
        );
        assert!(
            kept.trim_end() == view,
            "the view changed; if that is intended, regenerate {view_file} with TICKETD_UPDATE_VIEW_FIXTURES=1"
        );
        // A Codex task's output is read over the harness's own connection, and Codex can stop
        // one task alone.
        let task = &built["chat"]["background_tasks"][0];
        assert_eq!(task["output_source"], "rpc");
        assert_eq!(task["stoppable"], true);
        assert_eq!(task["state"], "running");
        assert!(task["owner"].is_null());
    }

    #[test]
    fn the_view_of_a_sub_agent_that_speaks_is_the_contract_the_interface_parses() {
        let (_, state, rows) = pinned_view(STORED_MESSAGES, VIEW_MESSAGES);
        let all: Vec<serde_json::Value> = rows
            .iter()
            .map(|row| serde_json::to_value(row).unwrap())
            .collect();
        let of = |kind: &str, owner: Option<&str>| -> Vec<&serde_json::Value> {
            all.iter()
                .filter(|row| row["kind"] == kind && row["owner"].as_str() == owner)
                .collect()
        };
        // The sub-agent's run holds its reasoning, message, files and report, in order.
        let own: Vec<&str> = all
            .iter()
            .filter(|row| row["owner"] == "task_a1")
            .map(|row| row["kind"].as_str().unwrap())
            .collect();
        assert_eq!(
            own,
            [
                "turn",
                "reasoning",
                "response",
                "steps",
                "steps",
                "files",
                "response"
            ]
        );
        assert!(
            all.iter()
                .filter(|row| row["owner"] == "task_a1")
                .all(|row| row["turn_id"] == "task_a1:run-1")
        );
        // The main agent's own: one reply and one files report, none of the sub-agent's.
        assert_eq!(of("response", None).len(), 1);
        assert_eq!(of("files", None).len(), 1);
        assert_eq!(of("reasoning", None).len(), 0);
        assert_eq!(state.sub_agents.len(), 1);
    }

    #[test]
    fn the_view_of_nested_codex_sub_agents_is_the_contract_the_interface_parses() {
        let stored: ticketd_core::ChatSnapshot = serde_json::from_str(
            &std::fs::read_to_string(CODEX_STORED).expect("the stored history"),
        )
        .expect("the stored history reads");
        let tracker = Tracker::from_snapshot(&stored.items, &stored.sub_agents);
        let live = ChatLive::idle();
        let state = super::chat_state(&stored.chat, &live, &tracker, &Surroundings::default());
        let rows: Vec<Item> = stored
            .items
            .iter()
            .flat_map(|record| items(record, &stored.chat, &live, None, &tracker))
            .collect();
        let view = serde_json::to_string_pretty(&json!({
            "chat": state,
            "items": rows,
            "cursor": 0,
        }))
        .unwrap();
        if std::env::var_os("TICKETD_UPDATE_VIEW_FIXTURES").is_some() {
            std::fs::write(CODEX_VIEW, format!("{view}\n")).expect("the view is written");
        }
        let kept = std::fs::read_to_string(CODEX_VIEW).expect(
            "the view; regenerate it with TICKETD_UPDATE_VIEW_FIXTURES=1 cargo test -p ticketd-desktop --lib chat_view",
        );
        assert!(
            kept.trim_end() == view,
            "the view changed; if that is intended, regenerate {CODEX_VIEW} with TICKETD_UPDATE_VIEW_FIXTURES=1"
        );

        // The main transcript holds one row, for the direct sub-agent, and none of the
        // sub-agents' own Steps or words; the nested one is in its parent's view.
        let all: Vec<serde_json::Value> = rows
            .iter()
            .map(|row| serde_json::to_value(row).unwrap())
            .collect();
        let main: Vec<&serde_json::Value> = all
            .iter()
            .filter(|row| row.get("owner").is_none())
            .collect();
        let kind_of =
            |value: &serde_json::Value| value["kind"].as_str().unwrap_or_default().to_owned();
        assert_eq!(
            main.iter()
                .filter(|row| kind_of(row) == "sub_agent")
                .count(),
            1
        );
        assert!(main.iter().all(|row| {
            kind_of(row) != "response"
                || row["turn_id"].is_null()
                || !row["turn_id"]
                    .as_str()
                    .unwrap_or_default()
                    .contains(":run-")
        }));
        assert_eq!(state.sub_agents.len(), 2);
        assert!(
            state
                .sub_agents
                .iter()
                .all(|agent| !agent.capabilities.brief)
        );
    }

    // --- A sub-agent's approval ---------------------------------------------------------

    /// What the host sends of a Chat while a sub-agent waits for approval after the main
    /// agent's turn ended: the host's stored history of each harness
    /// (`sub_agent_approval.stored.json`) and the live state it has then. The files are what
    /// `sub-agent-approval-view.test.ts` parses. Regenerated only with
    /// `TICKETD_UPDATE_VIEW_FIXTURES=1`.
    fn pending_approval(harness: &str) -> (ticketd_core::ChatSnapshot, ChatLive, ChatInteraction) {
        let stored_file = format!(
            "{}/../../../crates/ticketd-chat-host/tests/fixtures/{harness}/sub_agent_approval.stored.json",
            env!("CARGO_MANIFEST_DIR")
        );
        let stored: ticketd_core::ChatSnapshot =
            serde_json::from_str(&std::fs::read_to_string(&stored_file).expect("stored"))
                .expect("the stored history reads");
        let request = stored
            .items
            .iter()
            .find_map(|item| match item {
                ChatItem::Interaction(request)
                    if request.state == ChatInteractionState::Pending =>
                {
                    Some(request.clone())
                }
                _ => None,
            })
            .expect("a pending request");
        let live = ChatLive {
            activity: Activity::WaitingForYou,
            running: true,
            sub_agents: stored
                .sub_agents
                .iter()
                .filter(|record| {
                    record
                        .latest()
                        .is_some_and(|run| run.state == ChatSubAgentState::Running)
                })
                .count(),
            interactions: vec![ticketd_chat_host::LiveInteraction {
                interaction_id: request.id.clone(),
                kind: ticketd_chat_host::InteractionKind::Approval {
                    proposed_edits: None,
                    description: request.prompt.clone(),
                    reason: None,
                    decisions: vec![ApprovalDecision::Allow, ApprovalDecision::Deny],
                },
            }],
            ..ChatLive::idle()
        };
        (stored, live, request)
    }

    #[test]
    fn a_sub_agents_telemetry_reports_a_running_step_only_after_approval() {
        let (stored, mut live, mut request) = pending_approval("codex");
        let mut tracker = Tracker::from_snapshot(&stored.items, &stored.sub_agents);
        let current_step = |tracker: &Tracker, live: &ChatLive| {
            tracker
                .sub_agent_views(&stored.chat, live)
                .into_iter()
                .find(|agent| agent.id == "thr_a")
                .expect("the sub-agent that requested approval")
                .current_step
        };
        assert_eq!(current_step(&tracker, &live), None);

        request.state = ChatInteractionState::Answered;
        tracker.note(&ChatItem::Interaction(request));
        live.interactions.clear();
        assert_eq!(
            current_step(&tracker, &live).as_deref(),
            Some("Running touch notes.txt"),
        );
    }

    #[test]
    fn a_sub_agents_approval_names_the_sub_agent_and_waits_with_no_turn_running() {
        for (harness, asker, run, subject) in [
            (
                "claude",
                "Check limiter test coverage",
                "task_b:run-1",
                "npm test -- rate-limit",
            ),
            ("codex", "Editor", "thr_a:run-1", "touch notes.txt"),
        ] {
            let (stored, live, request) = pending_approval(harness);
            let tracker = Tracker::from_snapshot(&stored.items, &stored.sub_agents);
            let state = super::chat_state(&stored.chat, &live, &tracker, &Surroundings::default());
            let rows: Vec<serde_json::Value> = stored
                .items
                .iter()
                .flat_map(|record| items(record, &stored.chat, &live, None, &tracker))
                .map(|row| serde_json::to_value(row).unwrap())
                .collect();
            let shown = rows
                .iter()
                .find(|row| row["kind"] == "request")
                .expect("the request is shown");
            // It is the sub-agent's, in its run, and says what it would run without the
            // harness's name: the interface writes the sub-agent's before it.
            assert_eq!(shown["owner"], request_owner(&request), "{harness}");
            assert_eq!(shown["turn_id"], run, "{harness}");
            assert_eq!(shown["state"], "pending", "{harness}");
            assert_eq!(shown["title"], "wants to run", "{harness}");
            assert_eq!(shown["subject"], subject, "{harness}");
            assert_eq!(shown["options"][0]["approval_scope"], "allow_once");
            assert_eq!(shown["options"][1]["approval_scope"], "deny_once");
            // Its Step waits with it, and is the sub-agent's.
            let step = rows
                .iter()
                .find(|row| row["kind"] == "steps" && row["owner"] == shown["owner"])
                .expect("the sub-agent's Step");
            assert_eq!(step["steps"][0]["awaiting"], true, "{harness}");
            // The Chat waits for the person, with no turn running.
            assert_eq!(state.activity, "waiting");
            assert_eq!(state.turn_running, Some(false), "{harness}");

            // The Chats list says who asks; the notification says the card.
            let summary = super::summary(&stored.chat, &live, &tracker, &Surroundings::default());
            assert_eq!(
                summary.status.line(),
                format!("Approval needed · {asker}"),
                "{harness}"
            );
            assert_eq!(
                summary.status.notification(),
                format!("{asker} wants to run {subject}"),
                "{harness}"
            );

            let view = serde_json::to_string_pretty(&json!({
                "chat": state, "items": rows, "cursor": 0,
            }))
            .unwrap();
            let view_file = format!(
                "{}/../src/features/chats/{harness}-sub-agent-approval-view.json",
                env!("CARGO_MANIFEST_DIR")
            );
            if std::env::var_os("TICKETD_UPDATE_VIEW_FIXTURES").is_some() {
                std::fs::write(&view_file, format!("{view}\n")).expect("the view is written");
            }
            let kept = std::fs::read_to_string(&view_file).expect(
                "the view; regenerate it with TICKETD_UPDATE_VIEW_FIXTURES=1 cargo test -p ticketd-desktop --lib chat_view",
            );
            assert!(
                kept.trim_end() == view,
                "the view changed; if that is intended, regenerate {view_file} with TICKETD_UPDATE_VIEW_FIXTURES=1"
            );
        }
    }

    fn request_owner(request: &ChatInteraction) -> serde_json::Value {
        match &request.owner {
            ChatOwner::SubAgent { native_id } => json!(native_id),
            ChatOwner::Main => serde_json::Value::Null,
        }
    }

    #[test]
    fn a_pending_approval_keeps_its_sub_agent_owner_before_the_agent_record_commits() {
        let (mut stored, live, request) = pending_approval("claude");
        stored.sub_agents.clear();
        let tracker = Tracker::from_snapshot(&stored.items, &stored.sub_agents);
        let rows: Vec<serde_json::Value> = stored
            .items
            .iter()
            .flat_map(|record| items(record, &stored.chat, &live, None, &tracker))
            .map(|row| serde_json::to_value(row).unwrap())
            .collect();
        let shown = rows
            .iter()
            .find(|row| row["kind"] == "request")
            .expect("the request is shown");
        assert_eq!(shown["owner"], request_owner(&request));
        assert_eq!(shown["state"], "pending");
        assert_eq!(shown["title"], "wants to run");
        let summary = super::summary(&stored.chat, &live, &tracker, &Surroundings::default());
        assert_eq!(summary.status.line(), "Approval needed · Sub-agent");
    }

    #[test]
    fn the_view_of_an_ended_antigravity_sub_agent_is_the_contract_the_interface_parses() {
        let stored: ticketd_core::ChatSnapshot =
            serde_json::from_str(&std::fs::read_to_string(AGY_STORED).expect("the stored history"))
                .expect("the stored history reads");
        let tracker = Tracker::from_snapshot(&stored.items, &stored.sub_agents);
        let live = ChatLive::idle();
        let state = super::chat_state(&stored.chat, &live, &tracker, &Surroundings::default());
        let rows: Vec<Item> = stored
            .items
            .iter()
            .flat_map(|record| items(record, &stored.chat, &live, None, &tracker))
            .collect();
        let view = serde_json::to_string_pretty(&json!({
            "chat": state,
            "items": rows,
            "cursor": 0,
        }))
        .unwrap();
        if std::env::var_os("TICKETD_UPDATE_VIEW_FIXTURES").is_some() {
            std::fs::write(AGY_VIEW, format!("{view}\n")).expect("the view is written");
        }
        let kept = std::fs::read_to_string(AGY_VIEW).expect(
            "the view; regenerate it with TICKETD_UPDATE_VIEW_FIXTURES=1 cargo test -p ticketd-desktop --lib chat_view",
        );
        assert!(
            kept.trim_end() == view,
            "the view changed; if that is intended, regenerate {AGY_VIEW} with TICKETD_UPDATE_VIEW_FIXTURES=1"
        );

        // Antigravity reports a sub-agent's brief, words, and end state via brain/
        // observation, and cannot stop it alone: a finished run is "completed".
        let [agent] = state.sub_agents.as_slice() else {
            panic!("one sub-agent: {:?}", state.sub_agents);
        };
        assert_eq!(agent.title, "Session Auditor");
        assert_eq!(agent.status, "completed");
        // The name Antigravity gave the model when the sub-agent started, kept with it.
        assert_eq!(agent.model.as_deref(), Some("Gemini 3.1 Pro"));
        let capabilities = &agent.capabilities;
        assert_eq!(
            (
                capabilities.brief,
                capabilities.text,
                capabilities.end,
                capabilities.stop,
                capabilities.resume
            ),
            (true, true, true, false, false)
        );
        assert!(
            agent
                .brief
                .as_ref()
                .and_then(|brief| brief.text.as_deref())
                .is_some_and(|text| text.starts_with("Scan the session routes"))
        );
    }

    #[test]
    fn chat_state_changed_ignores_running_background_task_elapsed_ms_only() {
        let base_task = super::BackgroundTaskView {
            id: "bg-1".to_owned(),
            native_id: "bg-1".to_owned(),
            kind: "command",
            state: "running",
            owner: None,
            tool_id: None,
            title: "Build".to_owned(),
            command: Some("cargo build".to_owned()),
            summary: None,
            stopped_by: None,
            stop_reason: None,
            started_at: "2026-01-01T00:00:00Z".to_owned(),
            ended_at: None,
            elapsed_ms: Some(1_000),
            stoppable: true,
            output_available: false,
            output_source: "none",
            output_file: None,
            exit_code: None,
            harness_name: None,
        };
        let chat = chat(None);
        let tracker = Tracker::default();
        let mut prev = chat_state(&chat, &ChatLive::idle(), &tracker, &Surroundings::default());
        prev.background_tasks = vec![base_task];

        let mut tick = prev.clone();
        tick.background_tasks[0].elapsed_ms = Some(2_500);
        assert!(
            !super::chat_state_changed(&prev, &tick),
            "elapsed_ms tick on a running background task should not emit a chat event"
        );

        let mut finished = prev.clone();
        finished.background_tasks[0].state = "completed";
        finished.background_tasks[0].elapsed_ms = Some(2_500);
        assert!(super::chat_state_changed(&prev, &finished));

        let mut completed_elapsed = finished.clone();
        completed_elapsed.background_tasks[0].elapsed_ms = Some(2_600);
        assert!(
            super::chat_state_changed(&finished, &completed_elapsed),
            "non-running task elapsed_ms changes remain significant"
        );

        let mut title_changed = tick.clone();
        title_changed.title = "Renamed".to_owned();
        assert!(super::chat_state_changed(&prev, &title_changed));
    }

    #[test]
    fn sub_agent_telemetry_is_cached_once_finished_and_invalidated_on_new_tool() {
        let mut chat = chat(None);
        chat.harness = "claude".to_owned();
        chat.execution_folder = "/repo".to_owned();
        let sub_agent = sub_agent_record(
            "sub-1",
            Some("launch-1"),
            json!({"description":"Audit","subagent_type":"research","prompt":"Check code"}),
            vec![sub_agent_run("sub-1", 1, 1, ChatSubAgentState::Completed)],
        );
        let mut first_tool = tool(
            "read",
            r#"{"file_path":"/repo/a.rs"}"#,
            ChatToolState::Completed,
            None,
        );
        first_tool.id = "sub-tool-1".to_owned();
        first_tool.position = 1;
        first_tool.owner = ChatOwner::SubAgent {
            native_id: "sub-1".to_owned(),
        };
        let mut tracker = Tracker::from_snapshot(&[ChatItem::Tool(first_tool)], &[sub_agent]);
        tracker.tally_steps(&chat);
        let _ = super::take_step_tally_reads();
        let first = tracker.sub_agent_views(&chat, &ChatLive::idle());
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].title, "Audit");
        assert_eq!(first[0].kind.as_deref(), Some("research"));
        assert_eq!(
            first[0].brief.as_ref().and_then(|b| b.text.as_deref()),
            Some("Check code")
        );
        assert_eq!(first[0].steps_count, Some(1));
        assert!(tracker.sub_agent_telemetry.contains_key("sub-1"));

        // Second projection of finished sub-agent reuses cache with zero StepTally reads.
        tracker.tally_steps(&chat);
        let second = tracker.sub_agent_views(&chat, &ChatLive::idle());
        assert_eq!(super::take_step_tally_reads(), 0);
        assert_eq!(second, first);

        // Adding a new tool invalidates the cached telemetry for that sub-agent only.
        let mut second_tool = tool(
            "read",
            r#"{"file_path":"/repo/b.rs"}"#,
            ChatToolState::Completed,
            None,
        );
        second_tool.id = "sub-tool-2".to_owned();
        second_tool.position = 2;
        second_tool.owner = ChatOwner::SubAgent {
            native_id: "sub-1".to_owned(),
        };
        tracker.note(&ChatItem::Tool(second_tool));
        assert!(!tracker.sub_agent_telemetry.contains_key("sub-1"));
        tracker.tally_steps(&chat);
        let third = tracker.sub_agent_views(&chat, &ChatLive::idle());
        assert_eq!(third[0].steps_count, Some(2));
    }
}
