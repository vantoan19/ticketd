//! Shared ticket workflows for the desktop and CLI.
pub mod agent_skills;
pub mod app_channel;
pub mod connector_calls;
pub mod harnesses;
mod office;
mod ordered_names;
pub mod plugins;
pub mod terminal_ipc;
pub use search::{
    MetadataSelection, TicketMetadata, TicketMetadataPage, TicketRowPage, TicketWithUpdate,
};
mod artifact_discovery;
mod artifact_heads;
mod artifact_library;
mod artifact_links;
mod artifacts;
pub use artifact_discovery::{
    ArtifactDiscovery, ArtifactLookup, ArtifactLookupOutcome, ArtifactMatch, ArtifactMatchKind,
};
pub use artifact_library::{
    ArtifactLibraryAttempt, ArtifactLibraryEntry, ArtifactLibraryFilters, ArtifactLibraryPage,
    ArtifactLibraryQuery, ArtifactLibraryView, ArtifactPlanLink, ArtifactProject,
    ArtifactThumbnail, ArtifactTicketLink,
};
pub use artifact_links::{
    ArtifactCandidate, ArtifactOwner, ArtifactPin, ArtifactPlace, ArtifactReference,
    ArtifactReferenceOwner, ArtifactResolution, ArtifactTarget, LinkedArtifact,
};
pub use artifacts::DESIGN_ARRIVALS;
pub use artifacts::grouping::{
    ArtifactGrouping, ArtifactGroupingMember, ArtifactGroupingPlan, ArtifactGroupingResult,
    ArtifactGroupingUndo, ArtifactProposal, ArtifactProposalInput, ArtifactProposalOwner,
    ArtifactProposalVersion, ArtifactSuggestionScope, ArtifactSuggestions, ConfirmedGroup,
    GroupStatus, GroupedArtifact, UndoStatus, UndoneArtifact,
};
pub use artifacts::older::{
    ArtifactOlderChoice, ArtifactOlderCount, ArtifactOlderExtra, ArtifactOlderFiles,
    ArtifactOlderGroup, ArtifactOlderStep,
};
pub use artifacts::{
    ARTIFACT_DESIGN_MEMBER, ArtifactAttempt, ArtifactAttemptAdd, ArtifactAttemptDetail,
    ArtifactAttemptFinish, ArtifactAttemptPart, ArtifactAttemptReason, ArtifactAttemptState,
    ArtifactAttemptTarget, ArtifactCombined, ArtifactCombinedSave, ArtifactDesign,
    ArtifactDesignStatus, CombineChoice, CombineSide, DesignControl, DesignControlChoice,
    DesignControlKind, DesignControlValue, DesignDestination, DesignEdit, DesignFlow,
    DesignGoneScreen, DesignHand, DesignHandSave, DesignList, DesignMissing, DesignNote,
    DesignOmission, DesignPage, DesignPosition, DesignScreen, DesignSection, DesignState,
    DesignThing, DesignVersionChanges, DesignWords, NewArtifactAttempt, WordsRefused,
};
pub use artifacts::{
    Artifact, ArtifactAcceptance, ArtifactAvailability, ArtifactCleanup, ArtifactCleanupStatus,
    ArtifactConflict, ArtifactContinuation, ArtifactEdit, ArtifactHistoryEntry, ArtifactKeptMember,
    ArtifactListing, ArtifactMember, ArtifactProtection, ArtifactProtectionCode, ArtifactRelease,
    ArtifactReleaseOutcome, ArtifactReleaseStatus, ArtifactReview, ArtifactRevision, ArtifactSave,
    ArtifactSaveLink, ArtifactSaveOptions, ArtifactSaveStatus, ArtifactSource, ArtifactStart,
    ArtifactType, ArtifactVersion, ArtifactVersionCleanup, ArtifactView, ArtifactViewAcceptance,
    ArtifactViewApproval, ArtifactViewFile, ArtifactViewLink, ArtifactViewPin, ArtifactViewVersion,
    MissingArtifactMember, NewArtifact, NewArtifactMember,
};
pub use artifacts::{
    DESIGN_TOOL, DesignAnswer, DesignAsked, DesignCommand, DesignComment, DesignFault,
    DesignFaultKind, DesignLook, DesignLookPages, DesignLookScreen, DesignLooked, DesignNew,
    DesignOpened, DesignOutcome, DesignPartFound, DesignPartPage, DesignQuestionExchange,
    DesignReplied, DesignSaved, DesignScreenFile, DesignSeen, DesignVersion, DrawnPage,
    design_faults, design_part,
};
pub use artifacts::{DesignCopy, DesignCopySkip, has_design_copy};
pub use office::{
    Deck, DeckCrop, DeckFill, DeckLine, DeckParagraph, DeckPicture, DeckRun, DeckShape, DeckSlide,
    DeckStop, DeckText, PresentationContent, Sheet, SpreadsheetContent, WordPage,
    read_presentation, read_spreadsheet, read_word,
};
mod assigned_agent;
pub use assigned_agent::AssignedAgent;
mod agent_memory;
mod field_views;
pub use field_views::{FieldTest, TicketFieldCondition, TicketFieldFilter, TicketSort};
mod fields;
pub use agent_memory::{
    AgentMemory, MAX_MEMORY_CHARS, MemoryRecall, MemoryScope, MemoryStatus, MemoryVersion,
    NewAgentMemory, memory_offering_chat, memory_recall_isolated, owner_memory_access,
};
pub use fields::{
    FieldOption, FieldOptionRemoval, FieldType, ProjectField, ProjectFieldColumn, ProjectFieldEdit,
    ProjectFieldOverride, ProjectFieldRemoval, TicketFieldRef, TicketFieldValue,
    WorkspaceFieldDelete,
};
mod backlinks;
pub use backlinks::{
    Backlink, MentionPassage, MentionPassagePage, MentioningTicket, TicketMentions,
};
mod backup;
mod backup_archive;
mod restore;
pub use backup::BackupRecord;
pub use restore::RestoreOutcome;
#[cfg(feature = "test-restore-sync")]
pub use restore::{fail_final_restore_sync_for_test, fail_restore_sync_through_reopen_for_test};
mod backup_review;
mod restore_points;
pub use backup_review::{
    AttachmentBackupContent, BackupCheck, BackupInspection, SafetyBackup, SafetyBackupKind,
    WorkspaceSummary,
};
pub use restore_points::{
    DailyRestorePointOutcome, RESTORE_POINTS_KEPT, RestorePoint, RestorePointKind, RestorePointList,
};
mod context;
mod context_graph;
mod device;
pub use context_graph::{
    ContextGraph, ContextGraphContinuation, ContextGraphEdge, ContextGraphNode, ContextGraphPage,
    WorkspaceGraph, WorkspaceGraphRequest,
};
mod document_links;
pub use document_links::{
    ContextLink, DocumentBacklink, TicketDocumentMention, TicketDocumentMentions,
    derive_brief_heading, derive_heading,
};
mod current_work;
mod discussions;
mod participation;
pub use change_checks::{ChangeBaseline, ChangeCheck, ChangeTarget};
mod change_requests;
pub use change_requests::ChangeRequest;
pub use current_work::{CurrentWork, CurrentWorkGroup, CurrentWorkPlan};
pub use discussions::{
    AnchorState, ArtifactFeedback, ArtifactFeedbackComment, ArtifactSpot, Discussion,
    DiscussionAnchor, DiscussionEntry, DiscussionOutcome, DiscussionOutcomeKind, DiscussionPage,
    DiscussionSource, DiscussionSourceKind, DiscussionThread, FileAnchor, FileLocator,
    FileRevisionRef, HtmlStep, NewSelection, OutcomeTarget, OutcomeTicket, REGION_SCALE,
    TicketDiscussionOrigin, WishedSize,
};
pub use participation::{
    AgentRequest, AgentRequestState, AgentWork, ChatAgentChoice, ChatAgentElsewhere,
    ChatAgentInput, ChatAgents, ChatFollowUp, ChatInputSkips, DiscussionHistory, FirstMessage,
    MessageReference, MessageReferences, NewAgentRequest, TicketStart,
};
mod design_answerers;
mod design_messages;
mod design_questions;
mod design_waiting;
mod documents;
mod note_links;
mod note_tags;
mod whiteboard_arrangement;
mod whiteboard_batch;
mod whiteboard_chat;
mod whiteboard_find;
mod whiteboard_trash;
mod whiteboards;
pub use design_answerers::{DesignAnswerers, DesignAway, DesignChatAnswerer};
pub use design_messages::{
    DesignChanges, DesignHeldComment, DesignLooking, DesignMention, DesignPurpose, DesignRequest,
    DesignRequestComment, DesignRequestResult, DesignRequests, DesignSentLine, DesignTalkAnswer,
    DesignTalkBody, DesignTalkChange, DesignTalkChapter, DesignTalkComment, DesignTalkEntry,
    DesignTalkFilter, DesignTalkMessage, DesignTalkPage, DesignTalkPin, DesignTalkQuery,
    DesignTalkReply, DesignTalkScreen, DesignWork, DesignWorkJob,
};
pub use design_questions::DesignQuestion;
pub use design_waiting::{DesignDraft, DesignSending, DesignSpot, DesignWaiting};
pub use documents::{
    Document, DocumentInstructionProject, DocumentPatch, DocumentPlanContext, DocumentSearchResult,
    DocumentSummary, DocumentTicketContext,
};
pub use note_links::{NoteLink, NoteLinkKind};
pub use note_tags::{NoteTagChoice, TaggedNote};
pub use whiteboard_arrangement::Group;
pub use whiteboard_batch::{BoardOperation, BoardOperationResult, WrittenNote};
pub use whiteboard_chat::{ChatBoard, ChatSharedNotes, SharedNote};
pub use whiteboard_find::{
    BoardMatch, Connector, MoveTarget, NoteMatch, NoteMove, NotePlace, WhiteboardMatches,
};
pub use whiteboard_trash::Trashed;
pub use whiteboards::{
    Board, BoardPreview, NOTE_WIDTH, NewNote, Note, NoteChange, NoteMark, NoteSource, Place,
    PreviewNote, SCRATCHPAD_BOARD_ID,
};
mod duplicates;
pub use duplicates::{
    DependencyChoice, DependencyDecision, DependencyEdge, DuplicateDependencyPreview,
    ReplacementIssue, ReviewMode, WaitingOutcome, WaitingTicket,
};
mod instructions;
pub use instructions::{
    DocumentRole, EffectiveGuideSource, EffectiveTopicEntry, EffectiveTopicInstructions,
    EffectiveWorkflowGuide, InstructionDocument, InstructionMode, InstructionTarget,
    InstructionTopic, ProjectInstructions, ProjectInstructionsSummary, ProjectTopicSlot,
    ProjectWorkflowGuideChoice, ProjectWorkflowGuideMode, TopicInstructions, WorkspaceInstructions,
};
mod evidence;
mod provenance;
pub use provenance::{OriginChannel, RecordOrigin};
mod pull_requests;
pub use pull_requests::{
    GithubPullRequest, GithubPullRequestAttention, GithubPullRequestCheck,
    GithubPullRequestCheckSource, GithubPullRequestCheckState, GithubPullRequestCheckStatus,
    GithubPullRequestChecks, GithubPullRequestObservation, GithubPullRequestProblem,
    GithubPullRequestRead, GithubPullRequestReview, GithubPullRequestReviewDecision,
    GithubPullRequestRevision, GithubPullRequestState, GithubPullRequestWatch, LinkedPullRequest,
    PullRequestChanges, PullRequestChangesRead, PullRequestChangesSource,
};
mod failure;
pub use failure::FailureKind;
mod export;
mod instruction_export;
mod portable_export;
pub use portable_export::{
    ExportAttachment, ExportAttachmentKind, ExportStatus, MarkdownExport, MarkdownExportSource,
};
mod location;
pub use context::{ContextOptions, TicketContext};
pub use evidence::{
    Evidence, EvidenceInput, EvidenceKind, EvidencePage, EvidenceVersion, EvidenceViewPage,
};
pub use location::{
    WorkspaceFile, WorkspaceHealth, WorkspaceInfo, default_workspace_file, workspace_file,
    workspace_health,
};

mod plan_activity;
mod plan_records;
mod plan_reviews;
pub use plan_records::{
    PlanEvent, PlanEventChange, PlanFeedEntry, PlanRecord, PlanUpdate, UpdateDetails,
};
pub use plan_reviews::{
    OnceFor, OpenPlanTicket, PlanAcceptance, PlanChangeRoute, PlanChangeTarget, PlanChangedSince,
    PlanReport, PlanRequest, PlanReview, PlanReviewChange, PointMet, ReportPoint, ReportProof,
    SeenTicket, WaitingPlanReport,
};
mod plan_work;
mod plans;
pub use plan_activity::{PlanActivity, PlanActivityChange};
pub use plan_work::{
    PlanFlow, PlanFlowEdge, PlanFlowMember, PlanFlowTicket, PlanFlowWork, PlanWork,
    PlanWorkBlocker, PlanWorkGroup, PlanWorkMember, PlanWorkSummary,
};
pub mod connector_setup;
pub mod keys;
pub mod loopback;
mod retry;
pub mod source;
pub mod sync;
pub use retry::{WriteRequest, WriteResult};
mod graph;
mod hierarchy;
pub use graph::{DependencyGraph, GraphEdge, GraphNode};
mod git;
#[doc(hidden)]
pub use git::{Hooks, command as git_command};
mod disk_storage;
mod managed_worktrees;
pub use disk_storage::{
    StorageDepth, StorageEntryReview, StorageFreed, StorageItem, StorageReview, StorageRow,
    StorageSnapshot,
};
mod worktree_storage;
pub use managed_worktrees::{
    LinkedCommit, ManagedWorktree, ManagedWorktreeChild, ManagedWorktreeRemovalClaim,
    ManagedWorktreeUse, NewManagedWorktree, PreparedWorktree, SavedWorktree, WorktreeAvailability,
    WorktreeBranchChoices, WorktreeOwner, WorktreePrepareBlocker, WorktreeRemovalBlocker,
    WorktreeRemovalOutcome, WorktreeRemovalPreview,
};
pub use worktree_storage::WorktreeStorageMeasurement;
mod program_marks;
pub use program_marks::{ChatProgramMarks, ProgramMark};
mod project_remote;
mod projects;
mod relationships;
pub use relationships::RelationshipKind;
mod status_columns;
pub use status_columns::{
    BoardStatusLayout, BoardStatusScope, BoardStatusSummary, ProjectStatusCatalog,
    ProjectStatusColumn, ProjectStatusSource,
};
mod statuses;
pub use statuses::{
    ProjectStatus, ProjectStatusEdit, ProjectStatusRef, ProjectStatusRemovalPreview,
    ProjectStatusSourceChange, ProjectStatusSourceOutcome, ProjectStatusSourcePreview,
    ProjectStatusSourceSample, ProjectStatuses, RemovedProjectStatus, RemovedStatusTicket,
    StatusChange, StatusChangePreview, StatusImpactProject, StatusPlace,
};
mod search;
pub use search::{
    ActiveTicket, Availability, BoardCardImage, PrerequisiteCounts, SourcePill, TicketFilter,
    TicketOrder, TicketRow, TicketTagGroupFilter, TicketTypeCount, TicketTypeFilter,
};
mod sync_files;
pub use sync_files::{MissingTarget, SyncKind, SyncPart, SyncPartKind, SyncRecord, SyncValue};
mod hydrate;
mod read_scope;
mod session;
mod workspace_lock;
mod workspace_storage;
pub use session::{WorkspaceGuard, WorkspaceSession};
mod tag_filters;
pub use tag_filters::LibraryTagFilter;
mod tags;
pub use tags::{TicketTagGroupLookup, TicketTagGroupMember};
mod ticket_documents;
mod ticket_tag_group_organizing;
pub mod today;
pub use ticket_tag_group_organizing::RemovedTicketTagGroup;
mod scoped_tags;
pub use scoped_tags::TagCollection;
mod ticket_tag_groups;
pub use ticket_tag_groups::{
    TicketTag, TicketTagColor, TicketTagGroup, TicketTagGroupSelection, TicketTagLook,
    TicketTagVocabulary,
};
mod ticket_tag_icons;
pub use ticket_tag_icons::{TicketTagGlyph, TicketTagIcon};
mod ticket_tag_moves;
pub use ticket_tag_moves::{
    AppliedTicketTagMove, TicketTagMove, TicketTagMoveCandidate, TicketTagMoveChoice,
    TicketTagMoveConflict, TicketTagMoveDestination, TicketTagMovePreview, TicketTagMoveTag,
};
mod dispatch;
mod write_scope;
pub use plans::{
    Plan, PlanContext, PlanContextDependency, PlanContextDocument, PlanContextFile,
    PlanContextHeader, PlanContextTicket, PlanContextUpdate, PlanCountOutcome, PlanCounts,
    PlanView,
};

use std::{
    path::Path,
    time::{Duration, Instant},
};

#[cfg(any(not(feature = "perf-lab"), debug_assertions))]
use directories::ProjectDirs;
use rusqlite::{Connection, OpenFlags, params};
use serde::{Deserialize, Serialize};

mod counts;
mod history;
mod readiness;
pub use counts::{SidebarCounts, StatusCounts, TicketPeekCounts};
mod inbox;
pub use inbox::{
    InboxAttention, InboxEntry, NeedsInfoAttention, ReminderState, ReviewCycle, ReviewState,
};
#[cfg(all(feature = "perf-lab", not(debug_assertions), not(ticketd_perf_lab)))]
compile_error!(
    "the `perf-lab` feature cannot be enabled in a release build without `--cfg ticketd_perf_lab`"
);

mod activities;
mod attachment_browse;
pub use attachment_browse::{AttachmentBrowseCounts, AttachmentBrowseSort, AttachmentBrowseType};
mod attachment_cleanup;
mod attachment_current_work;
pub use attachment_current_work::{
    AttachmentBrowseRow, AttachmentContactSheetSource, AttachmentCurrentStack,
    AttachmentCurrentWork, AttachmentCurrentWorkNavigator, AttachmentFilesSearch,
    AttachmentNavigatorGroup, AttachmentSearchSource, AttachmentSearchStack, AttachmentStackMember,
    AttachmentWorkGroup,
};
mod attachment_home;
pub use attachment_home::{AttachmentHome, AttachmentHomePlan};
mod attachment_library;
pub use attachment_cleanup::AttachmentCleanupReview;
pub use attachment_cleanup::RemoteAttachmentRemoval;
mod attachment_previews;
mod attachment_retention;
mod attachment_revisions;
pub use attachment_revisions::{
    AttachmentContentUndo, AttachmentContentUpdate, AttachmentMerge, AttachmentRevision,
    DuplicateAttachmentCandidate, DuplicateAttachmentGroup, MergedAttachmentSource,
};
mod attachment_stack_pages;
pub use attachment_library::{AttachmentQuery, AttachmentSearchResult, AttachmentState};
pub use attachment_stack_pages::{AttachmentStackPage, AttachmentStackScope};
mod attachments;
mod upload_destination;
mod versions;
pub use attachment_previews::{
    ArtifactAttemptHtmlSession, ArtifactHtmlSession, AttachmentFileView, AttachmentHtmlBundle,
    AttachmentHtmlEntry, AttachmentHtmlPreview, AttachmentHtmlSession, AttachmentMedia,
    AttachmentPreview, DesignPictureKey, HTML_PREVIEW_BYTES, HTML_PREVIEW_ENTRY, PDF_PREVIEW_BYTES,
    PictureSize, PreviewStatus, PreviewUsage, PreviewUse, TEXT_EXCERPT_BYTES, TEXT_TAIL_BYTES,
    TEXT_WHOLE_BYTES, TextExcerpt, TextScope,
};
pub use upload_destination::{AttachmentUploadDestination, GoogleSignIn};
pub use versions::{RecordKind, Version, VersionSummary};
pub mod drive;
mod embedded_attachments;
pub use attachment_retention::{
    AttachmentProtection, AttachmentProtectionSummary, AttachmentUsage, DraftRetention,
};
pub use attachments::{
    Attachment, AttachmentFamily, AttachmentKind, AttachmentOpenTarget, AttachmentPurgeState,
    DEFAULT_ATTACHMENT_LIMIT, DISPLAY_NAME_LIMIT, MAX_BACKUP_FILE_BYTES, PlanTicketFiles,
    TicketFile,
};
pub use ticketd_s3 as s3;
mod advice;
mod agent_home;
mod agent_templates;
mod agents;
mod automation_advance;
mod automation_agents;
mod automation_background;
mod change_history;
mod proposals;
pub use automation_background::{DEFAULT_AUTOMATION_RUNS_AT_ONCE, MOST_AUTOMATION_RUNS_AT_ONCE};
mod automation_endings;
mod automation_examples;
mod automation_matching;
mod automation_run_machine;
mod automation_runs;
mod automation_schedule;
mod automation_steps;
mod automations;
mod change_checks;
mod change_token;
mod chat_suggestions;
mod chats;
mod events;
pub use activities::{
    Activity, ActivityFeedEntry, ActivityPatch, AgentUpdate, LatestUpdate, ReportedUpdate,
    UpdateBrief,
};
pub use advice::{
    ADVICE_TIMEOUT_MS, Advice, AdviceDispatch, AdviceSettlement, AdviceState, LeadInput, NewAdvice,
    ReplyStanding, WaitingReply,
};
pub use agent_home::{AgentChats, AgentHome};
pub use agent_templates::{AgentTemplate, agent_templates};
pub use agents::{Agent, AgentChanges, AgentSaved, RunsWith, owner_profile_access, restore_access};
pub use automation_advance::{AgentStart, RunAction, StartedBy, TicketData};
pub use automation_agents::{
    AgentHarness, AutomationAgent, AutomationAgentSettings, AutomationAgentTools,
};
pub use automation_examples::AutomationExample;
pub use automation_run_machine::{RunEnd, StepOutcome};
pub use automation_runs::{
    AutomationRun, AutomationRunAgain, AutomationRunOwner, AutomationRunScope, AutomationRunStatus,
    AutomationRunStep, AutomationRunSummary, AutomationRunTicket, AutomationStepStatus, RunAnswer,
    RunningAutomationRuns,
};
pub use automation_steps::AutomationNotification;
pub use automations::{
    AUTOMATION_TRIGGER_ID, Automation, AutomationDefinition, AutomationProblem, Check, Condition,
    NotifyTarget, Schedule, Step, StepAction, StepChange, Trigger, Weekday,
};
pub use change_history::{Revision, RevisionCause};
pub use chat_suggestions::{ChatSuggestion, SuggestedTicket};
pub use chats::TurnHarnesses;
pub use chats::addressing::{
    AddressedInput, Addressing, ChatContextReceipt, ChatSettledResult, ContextSection,
    ContextSectionKind, SessionModel,
};
pub use chats::artifacts::{
    ArtifactCard, ArtifactOriginChat, ChatArtifact, ChatArtifactFile, ChatFileCopy,
};
pub use chats::handover::{
    BeginHandover, BriefEdit, BriefKind, BriefOmission, BriefRoom, BriefSection, BriefSource,
    ChatHandover, ChatReleaseRecords, ChatResponsible, ContinueHandover, HandoverAccess,
    HandoverAccessSnapshot, HandoverAccountBinding, HandoverBlocker, HandoverBlockerCode,
    HandoverBrief, HandoverDesktopAccess, HandoverDivider, HandoverFolder, HandoverGroup,
    HandoverOutcome, HandoverPhase, HandoverPreview, HandoverReview, HandoverSection, HandoverSent,
    HandoverService, HandoverServiceState, HandoverServiceView, HandoverSide, HandoverSource,
    HandoverTarget, HandoverTerminal, HandoverTiming, HandoverTo, HandoverWait, HandoverWorktree,
    HeldChatMessage, HeldMessageKind, LeftOut, OutgoingEnd, PartVersion, ResponsibleAgent,
    SendHandover, TakenBack, handover_has_broader_permission,
};
pub use chats::journal::{
    ChatJournal, ChatJournalCutoff, JournaledChatBatch, SettledChatJournalCutoff,
};
pub use chats::line_comments as chat_line_comments;
pub use chats::turn_changes as chat_changes;
pub use chats::turn_screenshots as chat_turn_screenshots;
pub use chats::{
    AGENT_CHANGES_RECORD_NAME, AppliedChatObservations, BACKGROUND_TASK_OUTPUT_LIMIT,
    BACKGROUND_TASK_TEXT_LIMIT, BackgroundTaskKind, BackgroundTaskState, BackgroundTaskStopper,
    CHAT_AGENT_CHANGES_LIMIT, CHAT_CHANGE_TAIL, CHAT_EFFECTIVE_SETTINGS_LIMIT, CHAT_ID_VARIABLE,
    CHAT_NOTICE_LIMIT, CHAT_RESET_TIME_MAX, CHAT_TOOL_OUTPUT_LIMIT, Chat, ChatAgentChange,
    ChatArchive, ChatAttachment, ChatAttachmentContent, ChatAttachmentPreview, ChatBackgroundTask,
    ChatBackgroundTaskRuns, ChatBranchHome, ChatBranchTarget, ChatCatchUp, ChatChange,
    ChatContextRecord, ChatCreationReplay, ChatDelivery, ChatDeliveryDecision, ChatDiffHunk,
    ChatDiffLine, ChatDiffLineKind, ChatDispatch, ChatDispatchReceipt, ChatFileDiff,
    ChatFileDiffKind, ChatFilePatch, ChatFilePreviewReceipt, ChatFileRefreshError,
    ChatGuidePreview, ChatHistoryPage, ChatInputChange, ChatInputReceipt, ChatInputStanding,
    ChatInstructionProject, ChatInteraction, ChatInteractionKind, ChatInteractionState, ChatItem,
    ChatLink, ChatLinkKind, ChatLinkScope, ChatLinkTarget, ChatLinkedRecord, ChatListFilter,
    ChatListTicket, ChatLocalFilePreview, ChatMessage, ChatMessageNote, ChatMessageNoteKind,
    ChatNotice, ChatObservation, ChatObservationBatch, ChatOwner, ChatPatch, ChatPlannedWrite,
    ChatPlannedWriteKind, ChatProjectMatch, ChatQueueEdit, ChatReceiptReader, ChatRecord, ChatRole,
    ChatRuntimeLoss, ChatSession, ChatSessionOrigin, ChatSnapshot, ChatStartPicks, ChatSubAgent,
    ChatSubAgentInputOutcome, ChatSubAgentRun, ChatSubAgentState, ChatSubAgentStopper,
    ChatSubmissionAttempt, ChatSubmissionIntent, ChatSummary, ChatTool, ChatToolState, ChatTurn,
    ChatTurnOrigin, ChatTurnReceipt, ChatTurnStarter, ChatTurnState, ChatWorkflowGuide,
    ChatWorkflowGuideStatus, ChatWorkflowGuideView, ChatWriteCredit, CheckedChatFile,
    CliChatLinkResult, CliChatLinksResult, ClickedChatFileConsent, CodexAccount, FolderChat,
    NewBranchChat, NewChat, PickedLocalFilePreview, PreparedChatInput, RefreshableChatFilePreview,
    ReviewHandoff, ReviewHandoffUnavailable, RewrittenNote, SCRATCHPAD_VARIABLE, SelectedChatFile,
    SubAgentLinkedTicket, TicketLinkedSubAgent, TicketWorkAction, TicketWorkAttempt,
    TicketWorkReceipt, TicketWorkState, TicketWorkWorker, TicketWriteCredits, TicketWritingAgent,
    UnusedStartPicks, ZipPreviewEntry, chat_file_comment_revision, checked_chat_file,
    preview_clicked_chat_file, preview_clicked_chat_file_with_refresh, preview_heic,
    preview_local_chat_file_with_refresh, preview_picked_file, read_zip_entry, read_zip_listing,
    recorded_diffs, sub_agent_title,
};
pub use chats::{ChatGitComparison, ChatRecording, GitChanges, GitComparisonScope};
pub use events::{AUTOMATION_RUN_ID_VARIABLE, WorkspaceActor, WorkspaceEvent, WorkspaceEventType};
pub use history::{HistoryEntry, Status};
pub use project_remote::{ProjectRemoteCandidate, ProjectRemoteDetection, detect_project_remote};
pub use projects::{
    CheckoutRegistration, CheckoutRemoteMismatch, Project, ProjectArchiveOutcome,
    ProjectRemoteChange,
};
pub use proposals::{
    AffectedAutomation, AppliedChange, Proposal, ProposalReview, ProposalState, ProposedChange,
};
pub use readiness::Readiness;

mod format;
pub use format::FORMAT_VERSION;
#[cfg(feature = "test-schema")]
pub use workspace_storage::create_workspace_at_format_version;

/// What to add to "ticket ... was not found" when the text cannot be a reference.
/// Identifiers (UUIDs) are left alone: the mistake there is not the format.
fn not_found_hint(reference: &str) -> String {
    if document_links::is_ticket_reference(reference) || reference.matches('-').count() >= 4 {
        return String::new();
    }
    let upper = reference.to_ascii_uppercase();
    if upper != reference && document_links::is_ticket_reference(&upper) {
        return format!("; references are case-sensitive, did you mean '{upper}'?");
    }
    "; a reference is T-, a two-letter device code and a number, for example T-KQ12".to_owned()
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    ConnectorSignIn(#[from] connector_setup::ConnectorFailure),
    #[error("cannot reopen workspace at {}: {source}. Restore the workspace file or make its folder available, then retry", path.display())]
    WorkspaceUnavailable {
        path: std::path::PathBuf,
        #[source]
        source: Box<Error>,
    },
    #[error("Drive: {0}")]
    Drive(#[from] drive::DriveError),
    #[error("attachment: {0}")]
    Attachment(String),
    #[error("artifact: {0}")]
    Artifact(String),
    /// A published upload folder whose recovery record cannot be used. Its bytes are kept.
    #[error(
        "attachment: damaged upload {id} ({reason}). Its files were kept; repair or remove the folder named {id} in the Workspace's attachments folder, then try again"
    )]
    DamagedUpload { id: String, reason: String },
    /// A file is larger than the workspace upload limit, in bytes.
    #[error("attachment: {}", upload_limit_message(*.limit))]
    UploadLimit { limit: u64 },
    /// A Project status that cannot be named, or a change to one that is refused.
    #[error("{0}")]
    ProjectStatus(String),
    /// A field, or a value for one, that is refused.
    #[error("{0}")]
    TicketField(String),
    /// A name that no saved Agent has, or that more than one has.
    #[error("{0}")]
    AssignedAgent(String),
    /// An invalid ticket type, or a refused change to its setup.
    #[error("{0}")]
    TicketType(String),
    #[error("{0}")]
    Template(String),
    #[error("ticket '{0}' was changed elsewhere since it was loaded")]
    TicketChanged(String),
    #[error("document '{0}' was changed elsewhere since it was loaded")]
    DocumentChanged(String),
    #[error("document '{0}' was not found")]
    DocumentNotFound(String),
    #[error("Document '{0}' is not an agent guide")]
    NotWorkflowGuide(String),
    #[error("the title of these topic instructions is fixed")]
    FixedInstructionsTitle,
    #[error("manage Workspace instructions in Settings › AI › Instructions")]
    InstructionsRequireDesktop,
    #[error(
        "the instruction target is missing or has changed; read the current instructions before retrying"
    )]
    InstructionTargetChanged,
    #[error(
        "unknown instructions topic '{0}'; use tickets, updates, documents, files, evidence, plans, whiteboards or today; for a Design run `ticketd skills get design`"
    )]
    UnknownInstructionTopic(String),
    #[error("unknown instruction mode '{0}'; use append or replace")]
    InvalidInstructionMode(String),
    #[error(
        "project already has instructions for {} (document '{id}'{})",
        topic.as_str(),
        if *trashed { ", in trash; restore it instead" } else { "" }
    )]
    TopicInstructionsAlreadyExist {
        topic: InstructionTopic,
        id: String,
        trashed: bool,
    },
    #[error("Chat '{0}' was not found")]
    ChatNotFound(String),
    #[error("Chat '{0}' is in trash; restore it before sending")]
    ChatTrashed(String),
    /// Carries the pending handover, so a caller can name it.
    #[error("A handoff is waiting in this Chat. Finish or cancel it first.")]
    ChatHandoverPending(String),
    /// A saved message cannot go on by itself: the host saves why. Only some
    /// reasons carry a sentence for the person.
    #[error("{message}")]
    HandoverWaits { why: HandoverWait, message: String },
    /// A question, not a failure: ask, then send `restart_at` back as agreed.
    #[error("A restart is scheduled for this Chat. Confirm that it is cancelled first.")]
    RestartScheduled { restart_at: String },
    #[error(
        "input '{0}' already has a submission that may have been delivered; it is not submitted again"
    )]
    ChatSubmissionUnresolved(String),
    #[error("worktree: {0}")]
    Worktree(String),
    #[error("This computer has {} left. Creating a worktree needs 5 GB.", disk_storage::format_free_space(*free))]
    WorktreeDiskNearlyFull { free: u64 },
    #[error("Select this checkout from Worktrees, or choose another folder.")]
    WorktreeSelectionRequired,
    #[error("invalid Chat record: {0}")]
    Chat(String),
    #[error("{0}")]
    ChatJournal(String),
    #[error(
        "Cannot use the local Chat journal. Check available disk space and the Workspace folder permissions, then retry. {source}"
    )]
    ChatJournalUnavailable {
        #[source]
        source: Box<Error>,
    },
    #[error(
        "Cannot recover the local Chat journal for the backup. Open ticketd to finish saving Chat history, then retry. {source}"
    )]
    ChatJournalBackupRecovery {
        #[source]
        source: Box<Error>,
    },
    #[error("{0}")]
    InvalidChatLinkTarget(String),
    #[error("backup or restore failed: {0}")]
    Backup(String),
    /// The copy saved before a format migration could not be made, so nothing was migrated.
    /// Shared (`Arc`) so a session can keep the failure for callers queued behind it.
    #[error("{}", pre_migration_backup_message(.workspace, .source))]
    PreMigrationBackup {
        workspace: std::path::PathBuf,
        #[source]
        source: std::sync::Arc<Error>,
    },
    #[error(
        "cannot save a complete safety copy of the current workspace: {source}. The current workspace is unchanged. Repair missing current files, or restore the complete backup separately with `ticketd restore-workspace <backup> --target <new-database-path>`; this does not switch the desktop workspace"
    )]
    SafetyCopy {
        #[source]
        source: Box<Error>,
    },
    #[error(
        "backup or restore failed: workspace is in use; close other ticketd operations and retry: {source}"
    )]
    RestoreLock {
        #[source]
        source: std::io::Error,
    },
    #[error(
        "another ticketd upload or process is holding the attachment upload lock; wait for it to finish and retry: {source}"
    )]
    UploadLock {
        #[source]
        source: std::io::Error,
    },
    #[error(
        "backup or restore failed: restore failed: {source}{}",
        safety.as_deref().map_or_else(String::new, |path| format!("; safety backup: {}", path.display()))
    )]
    Restore {
        safety: Option<std::path::PathBuf>,
        #[source]
        source: Box<Error>,
    },
    #[error(
        "The restored workspace was installed. Its final directory sync failed ({source}).{}",
        safety_backup_sentence(safety.as_deref())
    )]
    RestoreInstalled {
        safety: Option<std::path::PathBuf>,
        #[source]
        source: Box<Error>,
    },
    #[error(
        "The replacement Workspace was installed. Accessing it failed ({source}).{}{}",
        safety_backup_sentence(safety.as_deref()),
        .sync_warning.as_deref().map_or_else(String::new, |warning| format!(" {warning}"))
    )]
    InstalledWorkspaceUnavailable {
        safety: Option<std::path::PathBuf>,
        sync_warning: Option<String>,
        #[source]
        source: Box<Error>,
    },
    #[error("workspace migration failed: {source}; the original data remains unchanged. Backup: {}. Restore it with `ticketd restore-workspace <backup>` or use the previous application version", backup.display())]
    Migration {
        backup: std::path::PathBuf,
        #[source]
        source: Box<Error>,
    },
    #[error(
        "This workspace uses the previous Effort schema. Open it with the previous version; its data has not been changed."
    )]
    LegacyEffortWorkspace,
    #[error("request ID was already used for different content: {0}")]
    RequestConflict(String),
    #[error("Today: {0}")]
    InvalidToday(String),
    #[error("the item changed since that action")]
    TodayUndoChanged,
    #[error("request ID must not be empty")]
    EmptyRequestId,
    #[error("request serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
    #[error("batch operation {index}: {source}")]
    BatchOperation {
        index: usize,
        #[source]
        source: Box<Error>,
    },
    #[error("invalid batch: {0}")]
    InvalidBatch(String),
    /// A failure inside a batch, worded with the batch's own `$name`s for tickets the
    /// batch created. Those tickets were never saved, so their references mean nothing to
    /// the caller. The cause is kept and decides the failure kind.
    #[error("{message}")]
    BatchNamed {
        message: String,
        #[source]
        source: Box<Error>,
    },
    #[error("invalid reminder time: {0}")]
    InvalidReminderTime(String),
    #[error("{0} has no reminder to snooze; set one first")]
    NoReminder(String),
    #[error("{reference} is already due at {current}; a snooze must move the reminder later")]
    SnoozeNotLater { reference: String, current: String },
    #[error("inbox entry {0} was not found")]
    InboxEntryNotFound(i64),
    #[error("invalid graph request: {0}")]
    InvalidGraphRequest(String),
    #[error("plan name must not be empty")]
    EmptyPlanName,
    #[error("plan name must be at most {0} characters")]
    PlanNameTooLong(usize),
    #[error("plan '{0}' was not found")]
    PlanNotFound(String),
    #[error(
        "checkout matches multiple projects ({0}); specify --project explicitly or remove a registration"
    )]
    AmbiguousProject(String),
    #[error("This folder is registered to {0}.")]
    CheckoutTaken(String),
    #[error("This folder is not registered to {0}.")]
    CheckoutNotRegistered(String),
    #[error("checkout path must be valid Unicode")]
    InvalidCheckoutPath,
    #[error("project name and path must not be empty")]
    EmptyProject,
    #[error("Enter a Project remote in host/owner/name format.")]
    InvalidProjectRemote,
    #[error(
        "Project remote {remote} belongs to {project}. Choose another remote or clear it on that project."
    )]
    ProjectRemoteTaken { remote: String, project: String },
    #[error("{0} already has a Project remote. Choose a project without one.")]
    ProjectAlreadyHasRemote(String),
    #[error("Register a checkout for {0} before linking it to a discovery repository.")]
    ProjectCheckoutRequired(String),
    #[error(
        "{0} is no longer in the saved discovery repositories. Reload the routes and choose a saved repository."
    )]
    SourceRepositoryNotListed(String),
    #[error("project '{0}' was not found")]
    ProjectNotFound(String),
    #[error("{0} is archived. Reactivate it, or choose another project.")]
    ProjectArchived(String),
    #[error("Set a Project remote on {0} before connecting its ticket source.")]
    ProjectRemoteRequired(String),
    #[error(
        "Project remote {remote} is on a different host from the {provider} source. Select a remote on the source's host to connect it."
    )]
    ProjectSourceHostMismatch { remote: String, provider: String },
    #[error(
        "Connect the {provider} ticket source with {repository} in its discovery repositories, then preview again."
    )]
    ProjectSourceNotConnected {
        provider: String,
        repository: String,
    },
    #[error("The connection preview changed. Preview again before confirming.")]
    ConnectSourceChanged,
    #[error("memory '{0}' was not found")]
    AgentMemoryNotFound(String),
    #[error("Only an Agent's Home Chat can offer a memory.")]
    NoHomeChat,
    #[error(
        "Agent memories are private to their owner and are not available inside a Chat or an \
         Automation."
    )]
    MemoryPrivate,
    #[error("invalid memory: {0}")]
    InvalidAgentMemory(String),
    #[error(
        "Only the person changes Agent profiles. Suggest the change with `ticketd proposal add`; \
         it applies once they accept it."
    )]
    ProfileNeedsApproval,
    #[error("agent '{0}' was not found")]
    AutomationAgentNotFound(String),
    /// Why a request for advice between Agents was refused.
    #[error("{0}")]
    Advice(String),
    #[error("{0}")]
    InvalidAgent(String),
    #[error("This Agent already has another Home Chat. Open it, or start a new one from it.")]
    AgentHomeChanged,
    #[error("proposal '{0}' was not found")]
    ProposalNotFound(String),
    #[error("This proposal was already accepted or declined.")]
    ProposalDecided,
    #[error("This changed since you reviewed it. Look at it again, then accept.")]
    ProposalChanged,
    #[error("invalid proposal: {0}")]
    InvalidProposal(String),
    #[error("earlier configuration '{0}' was not found")]
    RevisionNotFound(String),
    #[error("invalid agent: {0}")]
    InvalidAutomationAgent(String),
    #[error("This agent is used by {0}. Change that step first.")]
    AutomationAgentInUse(String),
    #[error("Automation '{0}' was not found")]
    AutomationNotFound(String),
    #[error("Automation run '{0}' was not found")]
    AutomationRunNotFound(String),
    #[error("Automation run: {0}")]
    AutomationRun(String),
    #[error("Its Automation was deleted, so it cannot be run again.")]
    AutomationRunAutomationDeleted,
    #[error("invalid Automation: {0}")]
    InvalidAutomation(String),
    #[error("This Automation cannot run yet. {0}.")]
    AutomationUnfinished(String),
    #[error("duplicate would create a cycle or self-link")]
    DuplicateCycle,
    #[error(
        "remove or review the source ticket’s blocking dependencies before marking it as a duplicate"
    )]
    DuplicateDependencies,
    #[error("choose a canonical ticket to mark a ticket as Duplicate")]
    DuplicateNeedsCanonical,
    #[error(
        "{0} is itself a duplicate of an issue that is not a known ticket (or that loops back), so it cannot be the original; choose the original ticket directly"
    )]
    DuplicateCanonicalUnresolved(String),
    #[error("a ticket cannot be related to itself")]
    RelationshipSelfLink,
    #[error("dependency review has changed; preview and choose again")]
    DependencyReviewChanged,
    #[error("the values to review changed; check them and choose again")]
    SyncReviewChanged,
    #[error(
        "this review was previewed for a different kind of review; preview again for a {0} review"
    )]
    DependencyReviewMode(duplicates::ReviewMode),
    #[error("a ticket cannot be reviewed against itself")]
    ReviewSameTicket,
    #[error("{0} cannot block itself")]
    DependencySelf(String),
    #[error("{blocker} can't block {dependent}: {detail}")]
    DependencyCycle {
        blocker: String,
        dependent: String,
        /// Says how the dependent already reaches the blocker, naming the loop once.
        detail: String,
    },
    #[error("this Plan is archived; reactivate it to change it")]
    PlanArchived,
    #[error("parent assignment would create a cycle or more than one level of subtickets")]
    InvalidHierarchy,
    #[error("tag name must not be empty")]
    EmptyTag,
    #[error(
        "a tag must be at most {max} characters and contain no commas, tabs or line breaks; shorten it or split it into separate tags"
    )]
    InvalidTag { max: usize },
    #[error("a tag group needs a name on one line, up to {max} characters")]
    InvalidTicketTagGroupName { max: usize },
    #[error("a tag group named '{0}' already exists; choose another name")]
    TicketTagGroupNameTaken(String),
    #[error("'{0}' is already a workspace tag; use a new name")]
    TicketTagNameTaken(String),
    #[error("this tag group no longer exists; reload the workspace tags")]
    TicketTagGroupNotFound,
    #[error("this tag no longer exists; reload the workspace tags")]
    TicketTagNotFound,
    #[error("a tag description must be one line, up to {max} characters")]
    InvalidTicketTagDescription { max: usize },
    #[error("a tag glyph name must be 1 to 64 lowercase letters, digits or underscores")]
    InvalidTicketTagGlyph,
    #[error("the tag image must be a valid static PNG thumbnail up to 96 pixels per side")]
    InvalidTicketTagImage,
    #[error("the name of this group changed to '{0}'; review it before renaming")]
    TicketTagGroupRenamed(String),
    #[error("the tag group order changed; review the current order before moving a group")]
    TicketTagGroupOrderChanged,
    #[error("{0}")]
    TicketTagGroupRestoreConflict(String),
    #[error("this tag is no longer in the group; reload the workspace tags")]
    TicketTagNotInGroup,
    #[error("the tag group choice on '{0}' changed; reload the item before editing again")]
    TicketTagGroupValueChanged(String),
    #[error("this tag is now a group value for this collection. Reload the workspace tags")]
    TagBecameGroupChoice,
    #[error("tag assignments changed while you reviewed the move")]
    TicketTagMoveReviewChanged,
    #[error("the tag membership changed; reopen Workspace Tags and choose the tag again")]
    TicketTagMoveMembershipChanged,
    #[error("choose one of the competing values for each item before applying")]
    InvalidTicketTagMoveChoices,
    #[error("choose one or more distinct tags outside the destination")]
    InvalidTicketTagMove,
    #[error("the move can no longer be reversed: {0}")]
    TicketTagMoveUndoChanged(String),
    #[error("ticket '{0}' is in trash; restore it before editing")]
    Trashed(String),
    #[error("document '{0}' is in trash; restore it with `ticketd document restore {0}` first")]
    DocumentTrashed(String),
    #[error("a related ticket is missing from the workspace")]
    MissingRelatedTicket,
    #[error("ticket title must not be empty")]
    EmptyTitle,
    #[error("a note needs text or a picture")]
    EmptyNote,
    #[error("this note changed while you were writing")]
    NoteChanged,
    #[error("{0} is not a note color")]
    UnknownNoteColor(String),
    #[error("Undo belongs to the desktop. Use `ticketd board trash` to take a note off its board")]
    UndoRequiresDesktop,
    #[error("choose notes of one board")]
    NotesNotOnOneBoard,
    #[error("note not found: {0}")]
    NoteNotFound(String),
    #[error("board not found: {0}")]
    BoardNotFound(String),
    #[error("Scratchpad is permanent and cannot be renamed or moved to Trash")]
    ScratchpadPermanent,
    #[error("a ticket title must be one line; put the rest in the description")]
    TitleNotOneLine,
    #[error("a ticket title must be at most {0} characters; put the rest in the description")]
    TitleTooLong(usize),
    #[error("ticket '{0}' was not found{hint}", hint = not_found_hint(.0))]
    NotFound(String),
    #[error("invalid evidence: {0}")]
    InvalidEvidence(String),
    #[error("evidence '{0}' was not found")]
    EvidenceNotFound(String),
    #[error("choose either new details or an existing Document, not both")]
    ConflictingActivitySupport,
    #[error("activity brief must not be empty")]
    EmptyActivityBrief,
    #[error("activity '{0}' was not found")]
    ActivityNotFound(String),
    #[error(
        "this discussion is not on a Document, so ticketd cannot confirm a Document change from it; ask for a change in a folder instead"
    )]
    ChangeTargetNotAvailable,
    #[error("the change was not recorded: {0}")]
    ChangeNotVerified(String),
    #[error("discussion '{0}' was not found")]
    DiscussionNotFound(String),
    #[error("comment '{0}' is not part of this discussion")]
    CommentNotFound(String),
    #[error("a comment must not be empty")]
    EmptyComment,
    #[error("a comment can be at most 20,000 characters")]
    CommentTooLong,
    #[error("the selected text is not in the saved Document")]
    SelectionNotFound,
    #[error("the selected text appears in several places; select more of the text around it")]
    SelectionAmbiguous,
    #[error("select at most 2,000 characters")]
    SelectionTooLong,
    #[error("that location cannot be used: {0}")]
    FileLocation(&'static str),
    #[error(
        "{reference} is owned by {provider}; edit its title and description there, and ticketd will synchronize the change"
    )]
    ExternalContent { reference: String, provider: String },
    #[error("{}", external_status_message(.reference, .provider, *.open, *.closure_unrecognized))]
    ExternalStatus {
        reference: String,
        provider: String,
        open: bool,
        /// The issue has an unknown state category, so Done or
        /// Canceled may be chosen here.
        closure_unrecognized: bool,
    },
    #[error("{0} is not owned by an external source, so there is nothing to refresh")]
    NotSynchronized(String),
    #[error("{0} is already a local ticket, so there is nothing to take over")]
    AlreadyLocal(String),
    #[error(
        "{reference} can still be read from {provider}, so ticketd cannot take ownership of it; refresh it or retry later"
    )]
    SourceAvailable { reference: String, provider: String },
    #[error(transparent)]
    Source(#[from] source::SourceError),
    #[error(transparent)]
    Publication(#[from] source::PublicationError),
    #[error("could not determine the application data directory")]
    NoDataDirectory,
    #[error("a file already exists at {}; ticketd never replaces an existing file, so choose a new name", .0.display())]
    FileExists(std::path::PathBuf),
    #[error("No folder at {0}. Choose the folder of a checkout.")]
    NoCheckoutFolder(String),
    #[error("could not access workspace directory: {0}")]
    Directory(#[from] std::io::Error),
    /// A file or folder the person named is missing or is not the kind needed.
    #[error("{0}")]
    Path(String),
    #[error("workspace database error: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("sync storage: {0}")]
    Remote(#[from] sync::remote::RemoteError),
    #[error("unreadable sync file: {0}")]
    SyncFile(String),
    #[error("{0}; update ticketd on this desktop to read it")]
    SyncFileFromNewer(String),
    #[error("the legacy issue identifier is already used by an issue at a different site")]
    SyncFileIdentityCollision,
    #[error("sync: {0}")]
    Sync(String),
    #[error(
        "workspace schema version {0} is newer than this application supports; update ticketd to open it"
    )]
    NewerSchema(i64),
    #[error("workspace uses unknown migration {0:?}; update ticketd to open it")]
    UnknownWorkspaceMigration(String),
    #[error(
        "refusing to migrate default workspace {} from format version {current_version} to {target_version} in a development build; set TICKETD_TEST_WORKSPACE to a disposable workspace file, or set TICKETD_ALLOW_DEV_MIGRATION=1 to migrate it",
        workspace.display()
    )]
    DevWorkspaceMigrationBlocked {
        workspace: std::path::PathBuf,
        current_version: i64,
        target_version: i64,
    },
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ticket {
    pub id: String,
    /// Device-local insertion order, highest first in newest lists; absent in older payloads.
    #[serde(default)]
    pub local_number: Option<i64>,
    pub trashed: bool,
    pub reference: String,
    pub title: String,
    pub status: Status,
    /// The status of the ticket's Project that it shows, left out when the built-in
    /// status of its kind applies.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_status: Option<ProjectStatusRef>,
    /// The Agent assigned to it. Assigning starts no work by itself.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assigned_agent: Option<AssignedAgent>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket_type: Option<TicketTypeRef>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_instructions: Option<String>,
    /// The named Workflow and current status for a ticket with Workflow-owned steps.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<TicketPlace>,
    /// The values of its fields, left out when it has none.
    #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<_>"))]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<TicketFieldValue>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    /// Device-local identity of the latest status change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_history_number: Option<i64>,
    pub body: String,
    /// Last content or organization change; unknown for legacy tickets with no dated records.
    #[serde(default)]
    pub updated_at: Option<String>,
    /// Latest authored note, selected by the core independently of ticket history.
    #[serde(default)]
    pub latest_update: Option<ReportedUpdate>,
    pub tags: Vec<String>,
    pub plan_id: Option<String>,
    pub project_id: Option<String>,
    pub availability: Option<String>,
    pub prerequisites: Vec<relationships::Prerequisite>,
    #[serde(default)]
    pub duplicate_of: Option<String>,
    #[serde(default)]
    pub duplicates: Vec<String>,
    /// Set when this duplicate's canonical ticket has itself become a Duplicate
    /// (its source closed it as one): the ticket that is now the original, so the
    /// designation can be moved there. Never changed automatically.
    #[serde(default)]
    pub duplicate_redirect: Option<String>,
    /// The external issue this ticket is or was, with current ownership and freshness.
    #[serde(default)]
    pub source: Option<source::ExternalSource>,
    /// The publication attempt that is running or whose outcome is unknown. While
    /// it is set the ticket cannot be published again.
    #[serde(default)]
    pub publication: Option<source::PublicationAttempt>,
    pub parent: Option<hierarchy::RelatedTicket>,
    pub children: Vec<hierarchy::RelatedTicket>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(try_from = "PatchInput")]
pub struct TicketPatch {
    pub title: Option<String>,
    pub body: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    /// The title the editor last loaded or saved. When set, a title change is
    /// rejected with `TicketChanged` if the stored title has moved on, so an
    /// editor never overwrites someone else's edit. Omitted by the CLI.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_title: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    /// The body the editor last loaded or saved; guards a body change like `expected_title`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_body: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    /// The status a person acted on. Check it in the write transaction so a
    /// decision can never overwrite a different status set elsewhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_status: Option<Status>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    /// The status change a decision or Undo applies to, checked in the same
    /// transaction. Zero expects a ticket with no recorded status change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_status_history_number: Option<i64>,
    /// A status named only by its kind. A ticket of that kind already keeps its status.
    pub status: Option<Status>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    /// A status by name or id in the ticket's Project, or a kind as people type it.
    /// JSON may also give a name in `status`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_status: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<TakeWorkflowOutcome>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    /// The id of the Project status a person acted on, checked like `expected_status`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_project_status: Option<String>,
    /// A saved Agent by name, handle or id to assign; null clears it.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_project_patch"
    )]
    pub assigned_agent: Option<Option<String>>,
    /// The id of the Agent a person saw assigned, or null for none, checked like
    /// `expected_status`.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_project_patch"
    )]
    pub expected_assigned_agent: Option<Option<String>>,
    /// A ticket type by name or ID; null clears it.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_project_patch"
    )]
    pub ticket_type: Option<Option<String>>,
    #[cfg_attr(
        feature = "desktop-bindings",
        ts(
            optional,
            type = "{ [key in string]?: string | number | boolean | null }"
        )
    )]
    /// Field values to set, each by field name or id; null empties a field.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub fields: std::collections::BTreeMap<String, serde_json::Value>,
    #[cfg_attr(
        feature = "desktop-bindings",
        ts(
            optional,
            type = "{ [key in string]?: string | number | boolean | null }"
        )
    )]
    /// The field values a person acted on, each checked like `expected_title`.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub expected_fields: std::collections::BTreeMap<String, serde_json::Value>,
    pub editing_agent: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_project_patch"
    )]
    pub project_id: Option<Option<String>>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_project_patch"
    )]
    pub plan_id: Option<Option<String>>,
}

/// [`TicketPatch`] as it is read: `status` takes a kind or a name.
#[derive(Deserialize)]
struct PatchInput {
    title: Option<String>,
    body: Option<String>,
    expected_title: Option<String>,
    expected_body: Option<String>,
    expected_status: Option<Status>,
    expected_status_history_number: Option<i64>,
    status: Option<String>,
    project_status: Option<String>,
    outcome: Option<TakeWorkflowOutcome>,
    expected_project_status: Option<String>,
    #[serde(default, deserialize_with = "deserialize_project_patch")]
    assigned_agent: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_project_patch")]
    expected_assigned_agent: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_project_patch")]
    ticket_type: Option<Option<String>>,
    #[serde(default)]
    fields: std::collections::BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    expected_fields: std::collections::BTreeMap<String, serde_json::Value>,
    editing_agent: Option<String>,
    #[serde(default, deserialize_with = "deserialize_project_patch")]
    project_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_project_patch")]
    plan_id: Option<Option<String>>,
}

impl TryFrom<PatchInput> for TicketPatch {
    type Error = &'static str;

    fn try_from(input: PatchInput) -> Result<Self, Self::Error> {
        let mut project_status = input.project_status;
        let status = match input.status {
            None => None,
            Some(text) => match text.parse() {
                Ok(kind) => Some(kind),
                Err(_) if project_status.is_none() => {
                    project_status = Some(text);
                    None
                }
                Err(_) => return Err("name the status once, in status or in project_status"),
            },
        };
        Ok(Self {
            title: input.title,
            body: input.body,
            expected_title: input.expected_title,
            expected_body: input.expected_body,
            expected_status: input.expected_status,
            expected_status_history_number: input.expected_status_history_number,
            status,
            project_status,
            outcome: input.outcome,
            expected_project_status: input.expected_project_status,
            assigned_agent: input.assigned_agent,
            expected_assigned_agent: input.expected_assigned_agent,
            ticket_type: input.ticket_type,
            fields: input.fields,
            expected_fields: input.expected_fields,
            editing_agent: input.editing_agent,
            project_id: input.project_id,
            plan_id: input.plan_id,
        })
    }
}

pub(crate) fn deserialize_project_patch<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(deserializer).map(Some)
}

fn safety_backup_sentence(safety: Option<&std::path::Path>) -> String {
    safety.map_or_else(String::new, |path| {
        format!(" Safety backup at {}.", path.display())
    })
}

fn upload_limit_message(limit: u64) -> String {
    let bound = if limit.is_multiple_of(1_048_576) {
        format!("{} MiB ({limit} bytes)", limit / 1_048_576)
    } else {
        format!("{limit} bytes")
    };
    if limit >= attachments::MAX_BACKUP_FILE_BYTES {
        return format!(
            "file is larger than the {bound} ticketd can keep, the most a backup can hold; choose a smaller file"
        );
    }
    format!(
        "file exceeds the workspace upload limit of {bound}; choose a smaller file, or raise the limit with `ticketd attachment limit --bytes <bytes>`"
    )
}

fn external_status_message(
    reference: &str,
    provider: &str,
    open: bool,
    closure_unrecognized: bool,
) -> String {
    if closure_unrecognized {
        format!(
            "{reference} has an unrecognized state on {provider}; choose Done or Canceled here, or check the issue there"
        )
    } else if open {
        format!(
            "{reference} is open on {provider}; locally choose Todo, In progress or In review. Closing is done on {provider}"
        )
    } else {
        format!(
            "{reference} is closed on {provider}, so its status follows the external issue; reopen it there to change it"
        )
    }
}

fn pre_migration_backup_message(workspace: &Path, source: &Error) -> String {
    if matches!(source, Error::UploadLock { .. } | Error::RestoreLock { .. }) {
        format!(
            "backup or restore failed: cannot create a pre-migration backup for {}: {source}",
            workspace.display()
        )
    } else {
        format!(
            "backup or restore failed: cannot create a pre-migration backup for {}: {source}; check available disk space and directory permissions, then retry",
            workspace.display()
        )
    }
}

/// How long an open waits for exclusive use while others merely have the
/// Workspace open: they may keep it open for as long as they run.
const OPEN_WORKSPACES_WAIT: Duration = Duration::from_secs(10);
/// How long an open waits for a migration or restore under way. Its holder is
/// at work and will finish (the lock is freed if its process dies), and a
/// migration on a busy machine has taken longer than ten seconds.
const MIGRATION_WAIT: Duration = Duration::from_secs(600);
/// Provisional bound on waiting for `.uploads.lock` before starting a pre-migration
/// backup, so a hung upload does not stall startup indefinitely.
pub(crate) const UPLOAD_LOCK_WAIT: Duration = Duration::from_secs(30);

pub(crate) fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

#[derive(Default)]
struct OpenTrace {
    upgraded: bool,
    initialized: bool,
    from_version: Option<i64>,
    migration_wait_ms: u64,
    exclusive_wait_ms: u64,
    upgrade_logged: bool,
    migration_wait_started: Option<Instant>,
    exclusive_wait_started: Option<Instant>,
}

impl OpenTrace {
    fn begin_migration_wait(&mut self) {
        self.finish_exclusive_wait();
        if self.migration_wait_started.is_none() {
            self.migration_wait_started = Some(Instant::now());
            tracing::info!("workspace open waiting for migration lock");
        }
    }

    fn finish_migration_wait(&mut self) {
        if let Some(started) = self.migration_wait_started.take() {
            let waited = elapsed_ms(started);
            self.migration_wait_ms = self.migration_wait_ms.saturating_add(waited);
            tracing::info!(
                elapsed_ms = waited,
                "workspace open migration lock wait finished"
            );
        }
    }

    fn begin_exclusive_wait(&mut self) {
        if self.exclusive_wait_started.is_none() {
            self.exclusive_wait_started = Some(Instant::now());
            tracing::info!("workspace open waiting for exclusive lock");
        }
    }

    fn finish_exclusive_wait(&mut self) {
        if let Some(started) = self.exclusive_wait_started.take() {
            let waited = elapsed_ms(started);
            self.exclusive_wait_ms = self.exclusive_wait_ms.saturating_add(waited);
            tracing::info!(
                elapsed_ms = waited,
                "workspace open exclusive lock wait finished"
            );
        }
    }

    fn finish_waits(&mut self) {
        self.finish_migration_wait();
        self.finish_exclusive_wait();
    }

    fn note_upgrade_needed(&mut self, version: i64) {
        self.from_version.get_or_insert(version);
        if !self.upgrade_logged {
            self.upgrade_logged = true;
            tracing::info!(
                from_version = version,
                to_version = FORMAT_VERSION,
                "workspace upgrade started"
            );
        }
    }

    fn emit_info(&self, observed: bool) -> bool {
        observed
            || self.upgraded
            || self.initialized
            || self.migration_wait_ms > 0
            || self.exclusive_wait_ms > 0
    }
}

fn wait_for_migration_lock(deadline: Instant, backoff_ms: &mut u64) -> Result<(), Error> {
    let now = Instant::now();
    if now >= deadline {
        return Err(Error::Backup(
            "workspace is in use and cannot be migrated; close other ticketd operations and retry"
                .into(),
        ));
    }
    let sleep = Duration::from_millis(*backoff_ms).min(deadline.saturating_duration_since(now));
    std::thread::sleep(sleep);
    *backoff_ms = (*backoff_ms * 2).min(25);
    Ok(())
}

/// Result of a fast startup check for whether opening a Workspace will run an
/// upgrade or wait on another process upgrading it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceUpgradeCheck {
    None,
    NeedsUpgrade,
    Waiting,
}

/// Where opening an old Workspace stands. A failed upgrade is the error `open` returns:
/// [`Error::Migration`] carries the backup path, [`Error::PreMigrationBackup`] the cause. Opening a
/// current-format Workspace reports nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpgradeState {
    /// The format is older than this version's, so a backup and an upgrade will run.
    NeedsUpgrade,
    /// Waiting for attachment uploads to finish and counting files before copying begins.
    PreparingBackup,
    /// Saving the backup made before the upgrade; `percent` is whole numbers, 0 to 100.
    BackingUp {
        percent: u8,
    },
    Upgrading,
    /// Another process holds the migration lock; its progress is not visible from here.
    Waiting,
    /// The Workspace is open and current.
    Done,
}

struct OpenOptions<'a> {
    open_workspaces_wait: Duration,
    migration_wait: Duration,
    upload_lock_wait: Duration,
    create: bool,
    observer: Option<&'a dyn Fn(UpgradeState)>,
    migration_guard: &'a MigrationGuard,
    keys: keys::Keys,
}

impl<'a> OpenOptions<'a> {
    fn new(migration_guard: &'a MigrationGuard) -> Self {
        Self {
            open_workspaces_wait: OPEN_WORKSPACES_WAIT,
            migration_wait: MIGRATION_WAIT,
            upload_lock_wait: UPLOAD_LOCK_WAIT,
            create: true,
            observer: None,
            migration_guard,
            keys: keys::Keys::default(),
        }
    }
}

pub struct Workspace {
    connection: Connection,
    chat_write_budget: Option<write_scope::ChatWriteBudget>,
    worktree_space_probe: Option<disk_storage::WorktreeSpaceProbe>,
    keys: keys::Keys,
    acting_local_person: bool,
    clean_upload_watermark: Option<sync::engine::CleanUploadWatermark>,
    clean_attachment_sync: Option<sync::attachments::CleanAttachmentSyncEntry>,
    _lock: std::fs::File,
}

impl Drop for Workspace {
    fn drop(&mut self) {
        crate::write_scope::discard_deferred_restores(&self.connection);
    }
}

impl Workspace {
    pub fn open_default() -> Result<Self, Error> {
        Self::open(default_path()?)
    }

    /// Fast pre-reveal check of whether opening the default Workspace will upgrade
    /// or wait on another process upgrading it, without creating files or blocking.
    pub fn check_default_upgrade_needed() -> WorkspaceUpgradeCheck {
        let Ok(path) = default_path_unchecked() else {
            return WorkspaceUpgradeCheck::None;
        };
        Self::check_upgrade_needed(path)
    }

    /// Fast non-blocking check of whether opening `path` will run a format upgrade
    /// or wait on an existing migration lock.
    pub fn check_upgrade_needed(path: impl AsRef<Path>) -> WorkspaceUpgradeCheck {
        let guard = MigrationGuard::from_environment();
        Self::check_upgrade_needed_with_guard(path.as_ref(), &guard)
    }

    pub(crate) fn check_upgrade_needed_with_guard(
        path: &Path,
        guard: &MigrationGuard,
    ) -> WorkspaceUpgradeCheck {
        let resolved = match std::fs::canonicalize(path) {
            Ok(resolved) => resolved,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return WorkspaceUpgradeCheck::None;
            }
            Err(_) => path.to_path_buf(),
        };
        let lock_path = workspace_lock::lock_path(&resolved);
        if lock_path.exists()
            && let Ok(lock) = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&lock_path)
        {
            use fs2::FileExt;
            if let Err(error) = FileExt::try_lock_shared(&lock)
                && error.raw_os_error() == fs2::lock_contended_error().raw_os_error()
            {
                return WorkspaceUpgradeCheck::Waiting;
            }
        }
        // Only SQLite may open the file. A plain handle closed here would drop every
        // POSIX lock this process holds on it, and another process closing the
        // Workspace would then delete the WAL a warm session is still writing to.
        let read_flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let rw_flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let read_state = |flags| -> rusqlite::Result<(i64, bool)> {
            let connection = Connection::open_with_flags(&resolved, flags)?;
            connection.busy_timeout(Duration::ZERO)?;
            let version: i64 =
                connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
            if version <= 0 || version >= FORMAT_VERSION {
                return Ok((version, false));
            }
            let excluded: bool = connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name IN ('efforts', 'ticketd_backup_container', 'ticketd_backup_files'))",
                [],
                |row| row.get(0),
            )?;
            Ok((version, excluded))
        };
        let Ok((version, excluded)) = read_state(read_flags).or_else(|_| read_state(rw_flags))
        else {
            return WorkspaceUpgradeCheck::None;
        };
        if version > 0
            && version < FORMAT_VERSION
            && !excluded
            && guard.check(&resolved, version).is_ok()
        {
            WorkspaceUpgradeCheck::NeedsUpgrade
        } else {
            WorkspaceUpgradeCheck::None
        }
    }

    /// [`Workspace::open_default`] telling `observer` how an upgrade goes.
    pub fn open_default_observed(observer: &dyn Fn(UpgradeState)) -> Result<Self, Error> {
        Self::open_observed(default_path()?, observer)
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        let guard = MigrationGuard::from_environment();
        Self::open_within(path.as_ref(), OpenOptions::new(&guard))
    }

    #[cfg(test)]
    fn open_with_keys(path: &Path, keys: keys::Keys) -> Result<Self, Error> {
        let guard = MigrationGuard::from_environment();
        Self::open_within(
            path,
            OpenOptions {
                keys,
                ..OpenOptions::new(&guard)
            },
        )
    }

    /// [`Workspace::open`] telling `observer` how an upgrade goes, before it returns.
    pub fn open_observed(
        path: impl AsRef<Path>,
        observer: &dyn Fn(UpgradeState),
    ) -> Result<Self, Error> {
        let guard = MigrationGuard::from_environment();
        Self::open_within(
            path.as_ref(),
            OpenOptions {
                observer: Some(observer),
                ..OpenOptions::new(&guard)
            },
        )
    }

    /// Opens an initialized workspace without creating a missing database.
    /// Existing workspaces still receive the same migration and restore recovery.
    pub fn open_existing(path: impl AsRef<Path>) -> Result<Self, Error> {
        Self::open_existing_with_guard(path.as_ref(), &MigrationGuard::from_environment())
    }

    pub(crate) fn open_existing_with_guard(
        path: &Path,
        migration_guard: &MigrationGuard,
    ) -> Result<Self, Error> {
        Self::open_within(
            path,
            OpenOptions {
                create: false,
                ..OpenOptions::new(migration_guard)
            },
        )
        .map_err(|source| match source {
            error @ Error::DevWorkspaceMigrationBlocked { .. } => error,
            other => Error::WorkspaceUnavailable {
                path: path.to_path_buf(),
                source: Box::new(other),
            },
        })
    }

    /// [`Workspace::open`] with other bounds on its two waits, so a test of
    /// which wait applies does not have to sit one out.
    #[cfg(feature = "test-lock-waits")]
    pub fn open_with_lock_waits(
        path: impl AsRef<Path>,
        open_workspaces: Duration,
        migration: Duration,
    ) -> Result<Self, Error> {
        let guard = MigrationGuard::from_environment();
        Self::open_within(
            path.as_ref(),
            OpenOptions {
                open_workspaces_wait: open_workspaces,
                migration_wait: migration,
                ..OpenOptions::new(&guard)
            },
        )
    }

    /// [`Workspace::open_observed`] with custom lock waits, so tests can observe
    /// bounded pre-backup lock contention without waiting 30 seconds.
    #[cfg(feature = "test-lock-waits")]
    pub fn open_observed_with_lock_waits(
        path: impl AsRef<Path>,
        open_workspaces: Duration,
        migration: Duration,
        upload_lock: Duration,
        observer: &dyn Fn(UpgradeState),
    ) -> Result<Self, Error> {
        let guard = MigrationGuard::from_environment();
        Self::open_within(
            path.as_ref(),
            OpenOptions {
                open_workspaces_wait: open_workspaces,
                migration_wait: migration,
                upload_lock_wait: upload_lock,
                observer: Some(observer),
                ..OpenOptions::new(&guard)
            },
        )
    }

    fn open_within(path: &Path, options: OpenOptions<'_>) -> Result<Self, Error> {
        let started = Instant::now();
        let mut trace = OpenTrace::default();
        let has_observer = options.observer.is_some();
        let result = Self::open_within_trace(path, options, &mut trace);
        trace.finish_waits();
        let total_ms = elapsed_ms(started);
        match &result {
            Ok(_) => {
                if trace.emit_info(has_observer) {
                    tracing::info!(
                        elapsed_ms = total_ms,
                        upgraded = trace.upgraded,
                        initialized = trace.initialized,
                        from_version = trace.from_version,
                        to_version = FORMAT_VERSION,
                        migration_wait_ms = trace.migration_wait_ms,
                        exclusive_wait_ms = trace.exclusive_wait_ms,
                        "workspace opened"
                    );
                } else {
                    tracing::debug!(
                        elapsed_ms = total_ms,
                        to_version = FORMAT_VERSION,
                        "workspace opened"
                    );
                }
            }
            Err(error) => {
                if trace.emit_info(has_observer) {
                    tracing::warn!(
                        elapsed_ms = total_ms,
                        upgraded = trace.upgraded,
                        initialized = trace.initialized,
                        from_version = trace.from_version,
                        to_version = FORMAT_VERSION,
                        migration_wait_ms = trace.migration_wait_ms,
                        exclusive_wait_ms = trace.exclusive_wait_ms,
                        error_kind = error.kind().code(),
                        "workspace open failed"
                    );
                } else {
                    tracing::debug!(
                        elapsed_ms = total_ms,
                        error_kind = error.kind().code(),
                        "workspace open failed"
                    );
                }
            }
        }
        result
    }

    fn open_within_trace(
        path: &Path,
        options: OpenOptions<'_>,
        trace: &mut OpenTrace,
    ) -> Result<Self, Error> {
        let OpenOptions {
            open_workspaces_wait,
            migration_wait,
            upload_lock_wait,
            create,
            observer,
            migration_guard,
            keys,
        } = options;
        // The observer hears each change once, and is told when the open is done if it heard anything.
        let last = std::cell::Cell::new(None);
        let tell = |state| {
            if let Some(observer) = observer
                && last.get() != Some(state)
            {
                last.set(Some(state));
                observer(state);
            }
        };
        let mut flags = OpenFlags::default();
        if !create {
            flags.remove(OpenFlags::SQLITE_OPEN_CREATE);
        }
        use fs2::FileExt;
        let resolved = match path.canonicalize() {
            Ok(resolved) => Some(resolved),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        let path = resolved.as_deref().unwrap_or(path);
        let open_lock = || match resolved.as_deref() {
            Some(resolved) => workspace_lock::lock_file_resolved(resolved),
            None => workspace_lock::lock_file(path),
        };
        let migrating = Instant::now() + migration_wait;
        let mut migration_backoff_ms = 2u64;
        let mut exclusive_backoff_ms = 2u64;
        // Starts when exclusive use is first refused, and anew after each
        // wait for a migration: that one was not an open Workspace.
        let mut open_elsewhere: Option<Instant> = None;
        // While this open waits for exclusive use, warm sessions elsewhere are asked to
        // let go (ADR 0016).
        let mut release: Option<session::ReleaseRequest> = None;
        let mut try_fast_create = create && resolved.is_none();
        loop {
            let skip_shared = std::mem::replace(&mut try_fast_create, false)
                && !restore::pending(path)
                && !session::release_requested(path);
            if !skip_shared {
                let lock = open_lock()?;
                if let Err(error) = FileExt::try_lock_shared(&lock) {
                    if error.raw_os_error() != fs2::lock_contended_error().raw_os_error() {
                        return Err(error.into());
                    }
                    // Only a migration or a restore holds the lock exclusively.
                    open_elsewhere = None;
                    exclusive_backoff_ms = 2;
                    trace.begin_migration_wait();
                    tell(UpgradeState::Waiting);
                    wait_for_migration_lock(migrating, &mut migration_backoff_ms)?;
                    continue;
                }
                trace.finish_migration_wait();
                migration_backoff_ms = 2;
                // Another process waits for warm sessions to let go; opening now would
                // hold it off.
                if release.is_none() && session::release_requested(path) {
                    drop(lock);
                    wait_for_migration_lock(migrating, &mut migration_backoff_ms)?;
                    continue;
                }
                if restore::pending(path) {
                    drop(lock);
                    let recovery_lock = open_lock()?;
                    if let Err(error) = FileExt::try_lock_exclusive(&recovery_lock) {
                        if error.raw_os_error() != fs2::lock_contended_error().raw_os_error() {
                            return Err(error.into());
                        }
                        if release.is_none() {
                            release = Some(session::ReleaseRequest::new(path)?);
                        }
                        trace.begin_exclusive_wait();
                        wait_for_migration_lock(
                            *open_elsewhere
                                .get_or_insert_with(|| Instant::now() + open_workspaces_wait),
                            &mut exclusive_backoff_ms,
                        )?;
                        continue;
                    }
                    trace.finish_exclusive_wait();
                    exclusive_backoff_ms = 2;
                    release = None;
                    restore::recover(path)?;
                    continue;
                }
                let connection = Connection::open_with_flags(path, flags)?;
                crate::workspace_storage::configure(&connection)?;
                let (version, needs_upgrade) = crate::workspace_storage::format_state(&connection)?;
                if version > 0 && needs_upgrade {
                    migration_guard.check(path, version)?;
                    trace.note_upgrade_needed(version);
                    tell(UpgradeState::NeedsUpgrade);
                }
                if !needs_upgrade {
                    connection.pragma_update(None, "foreign_keys", "ON")?;
                    if last.get().is_some() {
                        tell(UpgradeState::Done);
                    }
                    if let Err(error) = keys.tidy(&connection) {
                        tracing::warn!(
                            error_kind = error.kind().code(),
                            "could not retry pending keychain cleanup"
                        );
                    }
                    return Ok(Self {
                        connection,
                        keys,
                        chat_write_budget: None,
                        worktree_space_probe: None,
                        acting_local_person: false,
                        clean_upload_watermark: None,
                        clean_attachment_sync: None,
                        _lock: lock,
                    });
                }
                drop(connection);
                drop(lock);
            }
            let lock = open_lock()?;
            if let Err(error) = FileExt::try_lock_exclusive(&lock) {
                if error.raw_os_error() != fs2::lock_contended_error().raw_os_error() {
                    return Err(error.into());
                }
                if skip_shared {
                    // Another process is creating or holding the workspace; fall back to
                    // the shared-lock pass so wait accounting and observer states match.
                    continue;
                }
                if release.is_none() {
                    release = Some(session::ReleaseRequest::new(path)?);
                }
                trace.begin_exclusive_wait();
                wait_for_migration_lock(
                    *open_elsewhere.get_or_insert_with(|| Instant::now() + open_workspaces_wait),
                    &mut exclusive_backoff_ms,
                )?;
                continue;
            }
            trace.finish_exclusive_wait();
            exclusive_backoff_ms = 2;
            release = None;
            if restore::pending(path) {
                restore::recover(path)?;
                continue;
            }
            let brand_new = create
                && matches!(
                    path.symlink_metadata(),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound
                )
                && path
                    .parent()
                    .is_none_or(|parent| parent.as_os_str().is_empty() || parent.is_dir());
            if brand_new {
                trace.initialized = true;
                session::remove_wal_files(path)?;
                crate::workspace_storage::clone_empty_workspace(path, flags)?;
                continue;
            }
            let mut connection = Connection::open_with_flags(path, flags)?;
            crate::workspace_storage::configure(&connection)?;
            let (version, needs_upgrade) = crate::workspace_storage::format_state(&connection)?;
            if version == 0 && format::is_empty_database(&connection)? {
                trace.initialized = true;
                drop(connection);
                session::remove_wal_files(path)?;
                crate::workspace_storage::clone_empty_workspace(path, flags)?;
                continue;
            } else if needs_upgrade {
                if version > 0 {
                    migration_guard.check(path, version)?;
                    trace.note_upgrade_needed(version);
                }
                let backup = if version > 0 {
                    Some(
                        Self::migration_backup(&connection, path, upload_lock_wait, &|state| {
                            tell(state)
                        })
                        .map_err(|source| Error::PreMigrationBackup {
                            workspace: path.to_path_buf(),
                            source: std::sync::Arc::new(match source {
                                // Its own text already says "backup or restore failed".
                                Error::Backup(reason) => Error::Path(reason),
                                other => other,
                            }),
                        })?,
                    )
                } else {
                    None
                };
                if version > 0 {
                    trace.upgraded = true;
                    tell(UpgradeState::Upgrading);
                } else {
                    trace.initialized = true;
                }
                let result = crate::workspace_storage::SCHEMA.migrate(&mut connection, version);
                if let Err(source) = result {
                    return Err(match backup {
                        Some(backup) => Error::Migration {
                            backup,
                            source: Box::new(source),
                        },
                        None => source,
                    });
                }
            }
            // Release exclusive ownership before acquiring the lifetime shared lock,
            // then recheck: restore may have run in between.
        }
    }

    pub fn set_trashed(
        &mut self,
        reference: &str,
        trashed: bool,
        agent: Option<&str>,
    ) -> Result<Ticket, Error> {
        write_scope::run(&self.connection, |scope| {
            // Trash and Restore change the ticket state even when it is already in Trash.
            let id = scope.even_if_trashed(reference)?;
            let old: bool =
                scope.query_row("SELECT trashed FROM tickets WHERE id = ?1", [&id], |row| {
                    row.get(0)
                })?;
            if old != trashed {
                crate::dispatch::before_ticket_change(scope, &id)?;
                scope.execute(
                    "UPDATE tickets SET trashed = ?1 WHERE id = ?2",
                    params![trashed, id],
                )?;
                history::record(
                    scope,
                    &id,
                    "trash",
                    if old { "trashed" } else { "active" },
                    if trashed { "trashed" } else { "active" },
                    agent,
                )?;
                if trashed {
                    crate::workflow_runs::ticket_trashed(scope, &id)?;
                }
            }
            read_ticket(scope, reference)
        })
    }

    pub fn ticket_history(&self, reference: &str) -> Result<Vec<HistoryEntry>, Error> {
        self.read(|_| {
            let id = relationships::id(&self.connection, reference)?;
            history::read(&self.connection, &id)
        })
    }

    pub fn add_activity_with_details(
        &mut self,
        reference: &str,
        brief: &str,
        agent: Option<&str>,
        details: Option<&str>,
        existing_document_id: Option<&str>,
    ) -> Result<Activity, Error> {
        // Blank details are no details: an untouched empty capture creates nothing.
        let details = details.filter(|text| !text.trim().is_empty());
        if details.is_some() && existing_document_id.is_some() {
            return Err(Error::ConflictingActivitySupport);
        }
        write_scope::run(&self.connection, |tx| {
            let ticket = tx.editable(reference)?;
            let activity = activities::add(tx, &ticket, brief, agent)?;
            let document_id = if let Some(body) = details {
                Some(activities::create_details_document(
                    tx,
                    activities::RecordOwner::Ticket,
                    &activity.id,
                    body,
                    agent,
                )?)
            } else if let Some(id) = existing_document_id {
                activities::linkable_document(tx, id)?;
                Some(id.to_owned())
            } else {
                None
            };
            tx.prepare_cached("UPDATE activities SET supporting_document_id = ?1 WHERE id = ?2")?
                .execute(rusqlite::params![document_id, activity.id])?;
            inbox::record(tx, &ticket, "activity", &activity.id, brief, agent)?;
            chats::auto_link::record_ticket_write(
                tx,
                &ticket,
                chats::auto_link::AutoWriteOp::Activity,
                false,
                None,
            )?;
            activities::get(tx, &ticket, &activity.id)
        })
    }
    pub fn edit_activity(
        &mut self,
        reference: &str,
        id: &str,
        patch: ActivityPatch,
    ) -> Result<Activity, Error> {
        write_scope::run(&self.connection, |scope| {
            let id_ticket = scope.editable(reference)?;
            let (activity, brief_changed) = activities::edit(scope, &id_ticket, id, patch)?;
            if brief_changed {
                chats::auto_link::record_ticket_write(
                    scope,
                    &id_ticket,
                    chats::auto_link::AutoWriteOp::Activity,
                    false,
                    None,
                )?;
            }
            Ok(activity)
        })
    }
    pub fn delete_activity(&mut self, reference: &str, id: &str) -> Result<(), Error> {
        write_scope::run(&self.connection, |scope| {
            let id_ticket = scope.editable(reference)?;
            scope.execute("INSERT INTO document_opens (document_id) SELECT id FROM documents WHERE originating_activity_id = ?1 AND kept = 0 ON CONFLICT(document_id) DO NOTHING", [id])?;
            activities::delete(scope, &id_ticket, id)
        })
    }
    /// Read the latest authored Activity without loading its history.
    pub fn latest_update(&self, reference: &str) -> Result<Option<LatestUpdate>, Error> {
        self.read(|_| {
            let id = relationships::id(&self.connection, reference)?;
            activities::latest(&self.connection, &id)
        })
    }

    /// Read the report to inspect for review when ongoing work continues.
    pub fn latest_review_report(&self, reference: &str) -> Result<Option<LatestUpdate>, Error> {
        self.read(|_| {
            let id = relationships::id(&self.connection, reference)?;
            activities::latest_review_report(&self.connection, &id)
        })
    }

    /// Read only a report proven to belong to the specified current Inbox review.
    pub fn inbox_review_report(
        &self,
        reference: &str,
        review_number: i64,
    ) -> Result<Option<LatestUpdate>, Error> {
        use rusqlite::OptionalExtension as _;
        self.read(|_| {
            let (id, trashed, status, status_history_number): (
                String,
                bool,
                String,
                Option<i64>,
            ) = self
                .connection
                .prepare_cached(
                    "SELECT t.id, t.trashed, t.status,
                            (SELECT MAX(number) FROM ticket_history WHERE ticket_id = t.id AND kind = 'status')
                     FROM tickets t WHERE t.reference = ?1",
                )?
                .query_row([reference], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                })
                .optional()?
                .ok_or_else(|| Error::NotFound(reference.into()))?;
            let status: Status = status.parse()?;
            if trashed
                || status != Status::InReview
                || status_history_number != Some(review_number)
            {
                return Ok(None);
            }
            activities::inbox_review_report(&self.connection, &id, review_number)
        })
    }

    /// The first update an agent wrote anywhere in this Workspace, if any.
    pub fn first_agent_update(&self) -> Result<Option<AgentUpdate>, Error> {
        self.read(|_| activities::first_by_agent(&self.connection))
    }

    pub fn activity_feed(
        &self,
        reference: &str,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<ActivityFeedEntry>, Error> {
        self.read(|_| {
            let id = relationships::id(&self.connection, reference)?;
            activities::feed(&self.connection, &id, limit, offset)
        })
    }

    /// The authored part of the feed, in the same newest-first order.
    pub fn activity_updates(
        &self,
        reference: &str,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<ActivityFeedEntry>, Error> {
        self.read(|_| {
            let id = relationships::id(&self.connection, reference)?;
            activities::newest(&self.connection, &id, limit, offset)
        })
    }

    pub fn activity_update_count(&self, reference: &str) -> Result<u32, Error> {
        self.read(|_| {
            let id = relationships::id(&self.connection, reference)?;
            activities::count(&self.connection, &id)
        })
    }

    pub fn activity(&self, reference: &str, id: &str) -> Result<Activity, Error> {
        self.read(|_| {
            let ticket_id = relationships::id(&self.connection, reference)?;
            activities::get(&self.connection, &ticket_id, id)
        })
    }

    pub fn activities(
        &self,
        reference: &str,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<Activity>, Error> {
        self.read(|_| {
            let id = relationships::id(&self.connection, reference)?;
            activities::read(&self.connection, &id, limit, offset)
        })
    }

    pub fn list_tickets(&self) -> Result<Vec<Ticket>, Error> {
        self.list_by_trash(false)
    }

    pub fn list_trash(&self) -> Result<Vec<Ticket>, Error> {
        self.list_by_trash(true)
    }

    fn list_by_trash(&self, trashed: bool) -> Result<Vec<Ticket>, Error> {
        read_scope::run(&self.connection, |connection| {
            let presence = hydrate::TablePresence::probe(connection)?;
            let (meta_cols, activity_join) = hydrate::inlined_meta_sql("t", presence);
            let mut statement = connection.prepare_cached(&format!(
                "SELECT t.id, t.reference, t.title, t.status, t.body, t.project_id, t.plan_id, t.trashed, {}, t.number AS local_number, {meta_cols} \
                   FROM tickets t {activity_join} WHERE +t.trashed = ?1 ORDER BY t.number DESC",
                readiness::indicator_sql_with(
                    "t",
                    presence.external_ownership,
                    presence.dependencies,
                )
            ))?;
            let pairs = statement
                .query_map([trashed], hydrate::listed_ticket_with_meta_from_row)?
                .collect::<Result<Vec<_>, _>>()?;
            drop(statement);
            let mut tickets = Vec::with_capacity(pairs.len());
            let mut flags = Vec::with_capacity(pairs.len());
            for (ticket, meta_flags) in pairs {
                tickets.push(ticket);
                flags.push(meta_flags);
            }
            hydrate::hydrate_inlined_with_presence(connection, &mut tickets, &flags, presence)?;
            Ok(tickets)
        })
    }

    /// A full Ticket plus the eligible progress shown in List and Board rows.
    pub fn show_ticket_with_update(&self, reference: &str) -> Result<TicketWithUpdate, Error> {
        read_scope::run(&self.connection, |connection| {
            let ticket = read_ticket(connection, reference)?;
            let latest_update = activities::latest(connection, &ticket.id)?;
            Ok(TicketWithUpdate {
                ticket,
                latest_update,
            })
        })
    }

    pub fn show_ticket(&self, reference: &str) -> Result<Ticket, Error> {
        read_scope::run(&self.connection, |connection| {
            read_ticket(connection, reference)
        })
    }

    /// Trashed state for each existing reference in `refs`, in a single cached query.
    /// Missing references are absent from the returned map.
    pub fn ticket_trashed_by_references<'a>(
        &self,
        refs: impl IntoIterator<Item = &'a str>,
    ) -> Result<std::collections::HashMap<String, bool>, Error> {
        let mut unique: Vec<&str> = refs.into_iter().collect();
        if unique.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        unique.sort_unstable();
        unique.dedup();
        let refs_json = serde_json::to_string(&unique)?;
        read_scope::run(&self.connection, |connection| {
            let mut stmt = connection.prepare_cached(
                "SELECT reference, trashed FROM tickets
                  WHERE reference IN (SELECT value FROM json_each(?1))",
            )?;
            let found = stmt
                .query_map([refs_json], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<Result<_, _>>()?;
            Ok(found)
        })
    }
}

/// A ticket with everything shown about it. A write calls this at the end of its scope, so
/// the result is what the write left behind.
pub(crate) fn read_ticket(connection: &Connection, reference: &str) -> Result<Ticket, Error> {
    hydrate::one(connection, reference)
}

/// A ticket from a list query that selected `readiness::indicator_sql` as its ninth
/// column, followed by `local_number`: its availability needs no query of its own.
pub(crate) fn listed_ticket_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Ticket> {
    let mut ticket = ticket_from_row(row)?;
    ticket.availability = row.get(8)?;
    Ok(ticket)
}

fn ticket_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Ticket> {
    Ok(Ticket {
        id: row.get(0)?,
        local_number: Some(row.get("local_number")?),
        trashed: row.get(7)?,
        reference: row.get::<_, String>(1)?,
        title: row.get(2)?,
        status: row.get::<_, String>(3)?.parse().map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                3,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })?,
        project_status: None,
        assigned_agent: None,
        ticket_type: None,
        type_instructions: None,
        place: None,
        fields: Vec::new(),
        status_history_number: None,
        body: row.get(4)?,
        updated_at: None,
        latest_update: None,
        tags: Vec::new(),
        project_id: row.get(5)?,
        plan_id: row.get(6)?,
        availability: None,
        prerequisites: Vec::new(),
        duplicate_of: None,
        duplicates: Vec::new(),
        duplicate_redirect: None,
        source: None,
        publication: None,
        parent: None,
        children: Vec::new(),
    })
}

mod batch;
pub use batch::BatchOperation;
mod migration_guard;
use migration_guard::MigrationGuard;
pub use migration_guard::test_workspace_env;
mod ticket_change;
pub use ticket_change::{PlanTicketMove, SendBackOutcome, TicketChange};
mod workflow_runs;
pub use workflow_runs::chat_task as workflow_chat_task;
pub use workflow_runs::{
    Behind, DrivenStep, OpenedTicket, Reason, ReportSwitch, ReportWriting, Standing, StartStep,
    StepStarted, StepState,
};
pub use workflow_runs::{CheckRecord, PlaceCheck};
pub use workflow_runs::{StepAutomation, StepOtherAutomation};
mod templates;
pub use templates::{
    AgentMayDo, AgentsAllowed, AgentsQuestion, MAX_TEMPLATE_BYTES, PrivateKind, PrivateText,
    SavedTemplate, Template, TemplateApply, TemplateChoice, TemplateEntry, TemplateError,
    TemplateFrom, TemplateMissing, TemplateNeed, TemplateNeedKind, TemplatePart, TemplatePreview,
    TemplateSource, TemplateUndone, TemplateWriter, UsedTemplate, built_in_templates,
};

mod workflows;
pub use workflows::{
    AppliedSetup, ChangeTicketsRequest, ChangedTickets, DecisionKind, MappingGroup, MoveNotes,
    OutcomeWay, ProjectTypeChoice, ProjectWorkflowEdit, ResolvedWorkflowOutcome,
    ReviewedTicketsAnswer, ReviewedTicketsRequest, SetupAnswer, SetupChange, SetupPreview,
    SetupRequest, SetupUndone, StatusChoice, StepAccess, StepEntries, StepStarts, StepWho,
    StoppedAgent, TagConversionChoice, TagConversionDecision, TagConversionOffer,
    TagConversionPreview, TagConversionRow, TakeWorkflowOutcome, TicketDestination, TicketPlace,
    TicketType, TicketTypeName, TicketTypeRef, TypeEntries, UndoneTickets, VisitChange, WaitedFor,
    Workflow, WorkflowCounts, WorkflowDecision, WorkflowDuplicateDecision, WorkflowFollow,
    WorkflowOutcome, WorkflowOutcomeTarget, WorkflowRef, WorkflowResultOrigin, WorkflowSetup,
    WorkflowStep, WorkflowVisit, WorkflowWay,
};

/// Isolated home directory for `perf-lab` builds (`TICKETD_PERF_HOME`), returning
/// `None` if unset or blank.
#[cfg(feature = "perf-lab")]
pub fn perf_lab_home() -> Option<std::path::PathBuf> {
    perf_lab_home_from(std::env::var_os("TICKETD_PERF_HOME"))
}

#[cfg(feature = "perf-lab")]
pub(crate) fn perf_lab_home_from(value: Option<std::ffi::OsString>) -> Option<std::path::PathBuf> {
    value
        .filter(|raw| !raw.to_string_lossy().trim().is_empty())
        .map(std::path::PathBuf::from)
}

/// Where this device's real default workspace lives, ignoring `TICKETD_TEST_WORKSPACE`.
#[cfg(any(not(feature = "perf-lab"), debug_assertions))]
fn os_default_workspace_path() -> Result<std::path::PathBuf, Error> {
    let dirs = ProjectDirs::from("", "", "ticketd").ok_or(Error::NoDataDirectory)?;
    Ok(dirs.data_dir().join("workspace.sqlite3"))
}

/// Resolves the default workspace path given an optional `TICKETD_TEST_WORKSPACE` override.
fn resolve_default_path(
    test_workspace: Option<std::path::PathBuf>,
) -> Result<std::path::PathBuf, Error> {
    #[cfg(feature = "perf-lab")]
    {
        test_workspace.ok_or(Error::NoDataDirectory)
    }
    #[cfg(not(feature = "perf-lab"))]
    {
        // Development builds can exercise the desktop against a disposable workspace.
        #[cfg(debug_assertions)]
        if let Some(path) = test_workspace {
            return Ok(path);
        }
        #[cfg(not(debug_assertions))]
        let _ = test_workspace;
        os_default_workspace_path()
    }
}

/// Where the default workspace lives, without creating anything.
fn default_path_unchecked() -> Result<std::path::PathBuf, Error> {
    resolve_default_path(test_workspace_env())
}

/// Where the default workspace file is, without opening or creating anything, so a
/// failure to open it can still name the file.
pub fn default_workspace_path() -> Result<std::path::PathBuf, Error> {
    default_path_unchecked()
}

fn default_path() -> Result<std::path::PathBuf, Error> {
    let path = default_path_unchecked()?;
    if let Some(directory) = path.parent() {
        std::fs::create_dir_all(directory)?;
    }
    Ok(path)
}

/// Name the file or folder a person supplied when it is missing, unreadable, not
/// writable or of the wrong kind. A full disk keeps the generic workspace wording,
/// so it is still reported as a full disk.
pub(crate) fn path_error(role: &str, path: &std::path::Path, error: std::io::Error) -> Error {
    let shown = if path.as_os_str().is_empty() {
        std::path::Path::new(".")
    } else {
        path
    };
    match error.kind() {
        std::io::ErrorKind::NotFound => {
            Error::Path(format!("{role} not found: {}", shown.display()))
        }
        std::io::ErrorKind::NotADirectory => {
            Error::Path(format!("{role} is not a folder: {}", shown.display()))
        }
        std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded => {
            Error::Directory(error)
        }
        _ => Error::Path(format!(
            "cannot access {role} {}: {}",
            shown.display(),
            io_reason(&error)
        )),
    }
}

/// The cause of an I/O error in plain words, without the operating system's code or
/// the path some libraries append.
fn io_reason(error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::PermissionDenied => "permission denied".into(),
        std::io::ErrorKind::ReadOnlyFilesystem => "the folder is read-only".into(),
        std::io::ErrorKind::IsADirectory => "it is a folder".into(),
        _ => {
            let text = error.to_string();
            let text = text.split(" (os error").next().unwrap_or(&text);
            text.split(" at path").next().unwrap_or(text).to_lowercase()
        }
    }
}

#[cfg(test)]
mod perf_lab_isolation_tests {
    use super::resolve_default_path;
    #[cfg(feature = "perf-lab")]
    use super::{Error, perf_lab_home_from};
    use std::path::PathBuf;

    #[test]
    fn default_workspace_resolution_respects_perf_lab_isolation() {
        let isolated = PathBuf::from("/tmp/perflab/workspace.sqlite3");
        let resolved = resolve_default_path(Some(isolated.clone()));
        assert_eq!(resolved.ok(), Some(isolated));

        let unset = resolve_default_path(None);
        #[cfg(feature = "perf-lab")]
        assert!(matches!(unset, Err(Error::NoDataDirectory)));
        #[cfg(not(feature = "perf-lab"))]
        assert!(unset.is_ok());
    }

    #[cfg(feature = "perf-lab")]
    #[test]
    fn perf_lab_home_rejects_missing_or_blank_values() {
        assert_eq!(
            perf_lab_home_from(Some(std::ffi::OsString::from("/tmp/perflab/home"))),
            Some(PathBuf::from("/tmp/perflab/home"))
        );
        assert_eq!(perf_lab_home_from(None), None);
        assert_eq!(perf_lab_home_from(Some(std::ffi::OsString::from(""))), None);
        assert_eq!(
            perf_lab_home_from(Some(std::ffi::OsString::from("   "))),
            None
        );
    }
}
