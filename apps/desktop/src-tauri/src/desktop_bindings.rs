//! The Rust types emitted or accepted by the desktop IPC boundary.
//!
//! This inventory names boundary roots. ts-rs exports their field types recursively.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use serde_json::json;
use ticketd_core as core;
use ts_rs::{Config, ExportError, TS};

use crate::{
    BridgeFailure, artifact_attempt_commands, artifact_commands, artifact_organize_commands,
    attachment_commands, automation_commands, browser, chat_commands, chat_reports, chat_view,
    chats, drive_commands, folder_probe, plugin_connector_commands, plugin_folder_commands,
    quick_capture, quick_capture_prefs, restore_points, review_commands, screen_capture,
    source_commands, sync_commands, template_commands, template_draft_commands, terminal,
    ticket_agents, upgrade_progress, worktree_storage_commands,
};

fn export_bindings(config: &Config) -> Result<(), ExportError> {
    macro_rules! export {
        ($($ty:ty),+ $(,)?) => {
            $(<$ty>::export_all(config)?;)+
        };
    }

    // Workspace, startup recovery, and backups.
    export!(
        core::WorkspaceInfo,
        core::BackupInspection,
        core::RestorePointList,
        core::SafetyBackup,
        upgrade_progress::UpgradeSnapshot,
        restore_points::DailyRestorePointStatus,
    );

    // Proposed changes to Agents and Automations, and their history.
    export!(
        core::Proposal,
        core::ProposalReview,
        core::AppliedChange,
        core::Revision,
    );

    // Tickets, activity and evidence, graph projections, and Inbox.
    export!(
        core::SidebarCounts,
        core::Board,
        core::ChatSharedNotes,
        core::SharedNote,
        core::Note,
        core::NewNote,
        core::NoteSource,
        core::NoteChange,
        core::BoardPreview,
        core::Group,
        core::BoardMatch,
        core::NoteMatch,
        core::WhiteboardMatches,
        core::MoveTarget,
        core::NotePlace,
        core::Connector,
        core::NoteMove,
        core::NoteLink,
        core::NoteLinkKind,
        core::StatusCounts,
        core::BoardStatusLayout,
        core::Ticket,
        core::TicketRow,
        core::TicketPeekCounts,
        core::TicketFilter,
        core::TicketFieldFilter,
        core::TicketFieldCondition,
        core::FieldTest,
        core::TicketSort,
        core::ProjectStatusColumn,
        core::ProjectStatusSource,
        core::ProjectStatusSourceOutcome,
        core::ProjectFieldColumn,
        core::ProjectFieldOverride,
        core::FieldOption,
        core::ProjectField,
        core::ProjectFieldRemoval,
        core::WorkspaceFieldDelete,
        core::FieldOptionRemoval,
        core::ProjectStatuses,
        core::StatusChangePreview,
        core::ProjectStatusRemovalPreview,
        core::RemovedProjectStatus,
        core::TicketPatch,
        core::WorkflowSetup,
        core::WorkflowCounts,
        core::SetupRequest,
        core::SetupPreview,
        core::TemplateChoice,
        core::TemplatePreview,
        core::TemplateApply,
        core::TemplateUndone,
        core::AgentsQuestion,
        core::AgentsAllowed,
        core::TemplateMissing,
        template_draft_commands::TemplateDraft,
        template_draft_commands::DraftRevision,
        template_draft_commands::RemovedDraft,
        template_draft_commands::TemplateDraftSave,
        template_draft_commands::DraftSource,
        core::PrivateText,
        template_commands::TemplateFile,
        template_commands::SavedFile,
        template_commands::TemplateBuilt,
        template_commands::TemplateOf,
        core::SetupAnswer,
        core::SetupUndone,
        core::ChangeTicketsRequest,
        core::ChangedTickets,
        core::ReviewedTicketsRequest,
        core::ReviewedTicketsAnswer,
        core::MoveNotes,
        core::StoppedAgent,
        core::UndoneTickets,
        core::ContextGraph,
        core::ContextGraphPage,
        core::WorkspaceGraph,
        core::WorkspaceGraphRequest,
        core::DependencyGraph,
        core::Activity,
        core::ActivityFeedEntry,
        core::Evidence,
        core::EvidenceViewPage,
        core::LatestUpdate,
        core::AgentUpdate,
        core::InboxEntry,
        core::ReviewCycle,
        core::InboxAttention,
    );

    // Documents, Attachments, Projects, and Plans.
    export!(
        core::Document,
        core::DocumentSummary,
        core::DocumentSearchResult,
        core::DocumentPatch,
        core::Attachment,
        core::ArtifactDesignStatus,
        core::DesignVersionChanges,
        core::DesignGoneScreen,
        crate::design_pictures::DesignPicture,
        core::TicketFile,
        core::PlanTicketFiles,
        core::AttachmentRevision,
        core::AttachmentContentUpdate,
        core::AttachmentCurrentWorkNavigator,
        attachment_commands::CurrentWorkWithCounts,
        attachment_commands::AttachmentPageWithCounts,
        attachment_commands::AttachmentSearchRow,
        core::Project,
        core::ProjectArchiveOutcome,
        core::ProjectRemoteDetection,
        folder_probe::Favicon,
        core::Plan,
        core::PlanView,
        core::PlanActivity,
        core::PlanFlow,
        core::PlanRecord,
        core::PlanReview,
        core::PlanReviewChange,
        core::PlanChangeTarget,
        core::PlanChangeRoute,
        core::PointMet,
        core::ReportPoint,
        core::PlanRequest,
        core::ReportWriting,
        core::WaitingPlanReport,
        core::ReportSwitch,
        core::OpenPlanTicket,
        core::OnceFor,
        core::PlanReport,
        core::PlanAcceptance,
        core::PlanChangedSince,
        core::SeenTicket,
        core::PlanFeedEntry,
        core::PlanUpdate,
        core::PlanTicketMove,
        core::DiscussionPage,
        core::DiscussionThread,
        core::NewSelection,
        core::DiscussionHistory,
        core::FileLocator,
        core::DiscussionOutcome,
        core::DiscussionOutcomeKind,
        core::OutcomeTarget,
        core::OutcomeTicket,
        core::TicketDiscussionOrigin,
    );

    // Artifacts.
    export!(
        core::ArtifactView,
        core::ArtifactAttempt,
        core::ArtifactAttemptDetail,
        core::ArtifactCombined,
        core::ArtifactLibraryAttempt,
        artifact_attempt_commands::ArtifactAttemptChoice,
        artifact_attempt_commands::ArtifactAttemptRetried,
        artifact_attempt_commands::ArtifactAttemptSaved,
        core::ArtifactViewVersion,
        core::ArtifactViewAcceptance,
        core::ArtifactCleanup,
        core::ArtifactReleaseOutcome,
        core::ArtifactVersionCleanup,
        core::ArtifactCleanupStatus,
        core::ArtifactProtection,
        core::ArtifactProtectionCode,
        core::ArtifactKeptMember,
        core::ArtifactReleaseStatus,
        core::ArtifactSaveOptions,
        artifact_commands::ArtifactSourceInput,
        artifact_commands::ArtifactSaveInput,
        artifact_commands::ArtifactEditInput,
        artifact_commands::ArtifactVersionSave,
        ticketd_core::ArtifactCard,
        ticketd_core::ArtifactFeedback,
        ticketd_core::ArtifactFeedbackComment,
        ticketd_core::ChatArtifact,
        ticketd_core::ChatArtifactFile,
        ticketd_core::ArtifactOriginChat,
        ticketd_core::DesignRequests,
        ticketd_core::DesignQuestion,
        ticketd_core::DesignSentLine,
        chats::DesignAnswerersView,
        ticketd_core::DesignWork,
        ticketd_core::DesignTalkPage,
        ticketd_core::DesignWaiting,
        ticketd_core::DesignDraft,
        ticketd_core::DesignHand,
        ticketd_core::DesignHandSave,
        ticketd_core::DesignWords,
        ticketd_core::DesignControlValue,
        ticketd_core::DesignNew,
        ticketd_core::ArtifactSaveLink,
        artifact_organize_commands::ArtifactOwnerInput,
        artifact_organize_commands::ArtifactLinked,
        artifact_organize_commands::ArtifactLinkTarget,
        core::ArtifactResolution,
        core::ArtifactTarget,
        core::ArtifactCandidate,
        core::ArtifactPlace,
        core::ArtifactOlderCount,
        core::ArtifactOlderFiles,
        core::ArtifactOlderGroup,
        core::ArtifactOlderExtra,
        core::ArtifactOlderStep,
        core::ArtifactOlderChoice,
        core::ArtifactProposal,
        core::ArtifactProposalOwner,
        core::ArtifactProposalInput,
        core::ArtifactProposalVersion,
        core::ArtifactGroupingMember,
        core::ArtifactGroupingResult,
        core::ConfirmedGroup,
        core::GroupStatus,
        core::ArtifactGroupingUndo,
        core::UndoneArtifact,
        core::UndoStatus,
        core::ArtifactGrouping,
        core::GroupedArtifact,
        core::ArtifactViewPin,
    );

    // The Artifact library.
    export!(
        core::ArtifactLibraryQuery,
        core::ArtifactLibraryPage,
        core::ArtifactLibraryFilters,
        core::SpreadsheetContent,
        core::PresentationContent,
    );

    // Sources, GitHub, and refresh events.
    export!(
        BridgeFailure,
        source_commands::SourceFailure,
        source_commands::SourceEntry,
        source_commands::SourceHealth,
        source_commands::RefreshUpdate,
        core::GithubPullRequestAttention,
        core::GithubPullRequestWatch,
        core::GithubPullRequestRead,
        core::source::GithubIntegration,
        core::source::GithubHost,
        core::source::GithubRepository,
        core::source::SourceStatus,
        core::source::RefreshReport,
    );

    // Plugin Connectors, tool settings, and folder approval.
    export!(
        plugin_connector_commands::ConnectorDirectoryEntry,
        plugin_connector_commands::ConnectorView,
        plugin_connector_commands::FolderConnectResult,
        plugin_connector_commands::BrowserConnectorPrompt,
        plugin_folder_commands::InstalledPluginView,
        plugin_folder_commands::PluginFolderReview,
        plugin_folder_commands::PluginUpdateReview,
        core::connector_calls::ConnectorToolKey,
        core::connector_calls::ConnectorToolSetting,
        core::connector_calls::RecentConnectorCall,
        core::connector_setup::FolderConnectorView,
        core::plugins::ApprovedPlugin,
        core::plugins::PluginRemoval,
        core::source::PluginSignInChoice,
    );

    // Workspace sync and the desktop's sync status and conflict projections.
    export!(
        core::sync::SyncStatus,
        core::sync::SyncSettings,
        core::sync::SyncDevice,
        core::sync::SetupOptions,
        core::sync::SyncNotice,
        core::sync::SyncConflict,
        core::sync::SyncResolution,
        core::SyncKind,
        core::sync::SyncChoice,
        sync_commands::DesktopSyncStatus,
        sync_commands::ConflictSummary,
        sync_commands::Conflict,
        sync_commands::Resolution,
        sync_commands::VersionEntry,
        sync_commands::VersionDetail,
        sync_commands::ExitReport,
        sync_commands::Downloaded,
        sync_commands::SettingsChange,
    );

    export!(
        crate::handover_access::HandoverAccessView,
        crate::chats::HandoverSentView
    );
    export!(core::BriefEdit, core::HandoverSent);
    export!(
        crate::chats::HandoverChoices,
        crate::chats::SendHandoverInput,
        crate::chats::PreviewHandoverInput,
        crate::chats::HandoverPreviewView,
        crate::chats::HandoverTakenBack,
        crate::chats::HandoverCheck,
        crate::chats::HandoverSetAside,
        crate::chats::HeldMessage,
        crate::chats::SendHeldInput,
        crate::chats::WaitingReplyView,
    );

    // Chat snapshots, list, transcript items, and the typed Chat inputs.
    export!(
        chats::ChatFailure,
        chats::PreparedWorktree,
        chats::Opened,
        chats::Snapshot,
        chats::ChatHistoryChange,
        chat_view::Item,
        chat_view::ChatState,
        chat_view::Summary,
        chats::AttentionChats,
        chats::Overview,
        chats::LinkRef,
        chats::QueueEditSave,
        chats::QueueEditStatus,
        chats::NewChatInput,
        chats::BranchChatInput,
        chats::ContinueChatInput,
        chats::StartTicketInput,
        chats::QueuedDraft,
        chats::AttachmentInput,
        chats::DocumentSelection,
        chat_view::LinkedRecord,
        chat_view::Suggestion,
        chats::FolderFile,
        chats::HarnessStatus,
        chats::HarnessInfo,
        chats::HarnessReadiness,
        chats::HarnessSnapshotView,
        chats::TargetUsageView,
        chats::TargetCatalogView,
        chat_reports::HarnessOptionsView,
        chat_reports::ModelChoiceView,
        ticketd_chat_host::HarnessUsage,
        ticketd_chat_host::HarnessUsageUpdate,
        ticketd_chat_host::UsageState,
        ticketd_chat_host::UsageWindow,
        ticketd_chat_host::UsageScope,
        chat_commands::ChatOverview<Vec<(String, Vec<ticket_agents::TicketAgentView>)>>,
        ticket_agents::TicketAgentView,
        review_commands::SendBackResponse,
        review_commands::DecideStepResponse,
        review_commands::UndoSendBackResponse,
        core::ChatAttachmentPreview,
        core::ChatFileDiff,
        core::ChatListFilter,
        core::ManagedWorktree,
        core::WorktreeBranchChoices,
        core::WorktreeStorageMeasurement,
        core::WorktreeRemovalPreview,
        core::WorktreeRemovalOutcome,
        worktree_storage_commands::WorktreeRunningTerminal,
        worktree_storage_commands::StorageWorktreeRemovalPreview,
    );

    // Settings > Storage: the inventory, its review, and what freeing did.
    export!(
        core::StorageItem,
        core::StorageDepth,
        core::StorageRow,
        core::StorageSnapshot,
        core::StorageEntryReview,
        core::StorageReview,
        core::StorageFreed,
        worktree_storage_commands::AppliedStorageReview,
    );

    // Saved Agents and their Home Chats.
    export!(
        core::AgentMemory,
        core::NewAgentMemory,
        core::Agent,
        core::AgentChanges,
        core::AgentSaved,
        core::AgentHome,
        core::AgentRequest,
        core::AgentWork,
        core::MessageReferences,
        core::MessageReference,
        core::ChangeRequest,
        core::ContextSection,
        core::Advice,
        core::AgentChats,
        core::AgentTemplate,
    );

    // Automation definitions, settings, and run summaries/details.
    export!(
        core::StepState,
        core::StepAutomation,
        core::StepOtherAutomation,
        core::CheckRecord,
        core::WaitedFor,
        core::PlaceCheck,
        core::Standing,
        core::Behind,
        core::Reason,
        core::StartStep,
        core::StepStarted,
        core::Automation,
        core::AutomationAgent,
        core::AutomationAgentSettings,
        core::AutomationRun,
        core::AutomationRunSummary,
        core::RunningAutomationRuns,
        automation_commands::RunDetails,
        core::AutomationRunAgain,
        ticketd_connectors::reads::AutomationConnector,
        automation_commands::ListedAgent,
        automation_commands::RunsAtOnce,
    );

    // Native capture, embedded Browser, terminal registry, and the typed Drive picker results.
    export!(
        quick_capture::QuickCaptureContext,
        quick_capture_prefs::QuickCaptureSettings,
        screen_capture::ScreenCaptureResult,
        screen_capture::ScreenCapturePermission,
        crate::MainObjectOwner,
        browser::manager::BrowserOwner,
        browser::manager::BrowserBounds,
        browser::manager::BrowserTabInfo,
        browser::manager::BrowserScreenshotResult,
        browser::manager::BrowserEvent,
        browser::policy::BrowserPermissionKind,
        browser::policy::DownloadNoticeStatus,
        browser::site_decisions::BrowserSitePermission,
        browser::site_decisions::BrowserSiteDecisionKind,
        browser::site_decisions::BrowserSiteDecision,
        browser::external_apps::BrowserExternalAppAction,
        drive_commands::DriveConfiguration,
        drive_commands::DriveFiles,
        terminal::registry::TerminalStatus,
        terminal::registry::TerminalInfo,
        terminal::registry::TerminalFolderSource,
        terminal::registry::ResolvedTerminalFolder,
        terminal::registry::TerminalStreamEvent,
        terminal::registry::TerminalOutputPage,
        terminal::settings::TerminalSettings,
    );
    Ok(())
}

fn bindings(base: &Path, folder: &Path) -> std::io::Result<BTreeMap<PathBuf, String>> {
    let mut files = BTreeMap::new();
    if !folder.exists() {
        return Ok(files);
    }
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            files.extend(bindings(base, &path)?);
        } else if path
            .extension()
            .is_some_and(|ext| ext == "ts" || ext == "json")
        {
            let relative = path.strip_prefix(base).map_err(std::io::Error::other)?;
            let contents = fs::read_to_string(&path)?;
            let normalized = contents
                .lines()
                .map(str::trim_end)
                .collect::<Vec<_>>()
                .join("\n");
            files.insert(relative.to_owned(), format!("{normalized}\n"));
        }
    }
    Ok(files)
}

fn export_plugin_connector_ids(folder: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use core::connector_setup::PluginConnectorId;

    // Both profiles share the same wire type, even though only debug builds list Development.
    let ids: BTreeMap<_, _> = PluginConnectorId::ALL
        .into_iter()
        .map(|id| (id.as_str(), id))
        .collect();
    let path = folder.join("PluginConnectorId.ts");
    let types = fs::read_to_string(&path)?;
    let values = serde_json::to_string_pretty(&ids)?;
    fs::write(
        path,
        format!(
            "{types}\nexport const pluginConnectorIds = {values} as const satisfies {{ [Id in PluginConnectorId]: Id }};\n"
        ),
    )?;
    Ok(())
}

fn plugin_wire_fixtures() -> Result<serde_json::Value, serde_json::Error> {
    use core::connector_setup::{
        FolderConnectorView, LinearSourceChoice, PluginConnector, PluginConnectorId,
        PluginConnectorSignIn, PluginConnectorStatus,
    };
    use plugin_connector_commands::{ConnectorDirectoryEntry, ConnectorView};

    let built_in = ConnectorDirectoryEntry {
        connector: ConnectorView::BuiltIn(Box::new(PluginConnector {
            id: PluginConnectorId::Linear,
            name: "Linear",
            description: "Project work",
            host: None,
            opens: "Issues",
            reads: "Read issues",
            asks: "Change issues",
            sign_in: PluginConnectorSignIn::BrowserOrApiKey,
            uses_browser: true,
            status: PluginConnectorStatus::Disconnected,
            account: None,
            last_used_at: None,
            signed_in_at: None,
            sign_in_ended_at: None,
        })),
        linear_sources: vec![LinearSourceChoice {
            id: "linear-source".into(),
            name: "Linear team".into(),
            account: "Example team".into(),
            revision: "linear-revision".into(),
        }],
    };
    let folder = ConnectorDirectoryEntry {
        connector: ConnectorView::Folder(Box::new(
            plugin_folder_commands::FolderConnectorStatus::from(FolderConnectorView {
                id: "plugin:example:notes".into(),
                name: "Example Notes".into(),
                description: "Read notes".into(),
                plugin_name: "example".into(),
                server_name: "notes".into(),
                plugin_display_name: "Example".into(),
                host: None,
                opens: "Notes",
                reads: "Read notes",
                asks: "Change notes",
                sign_in: PluginConnectorSignIn::NoneRequired,
                sign_in_fields: Vec::new(),
                program: Some(core::plugins::ProgramPreview {
                    command: "./notes".into(),
                    args: Vec::new(),
                    cwd: None,
                    downloads_code: false,
                }),
                program_stopped: false,
                program_last_message: None,
                refresh_pending: false,
                binding_revision: None,
                plugin_changes_pending: false,
                uses_browser: false,
                status: PluginConnectorStatus::Connected,
                account: None,
                last_used_at: None,
                signed_in_at: None,
                sign_in_ended_at: None,
            }),
        )),
        linear_sources: Vec::new(),
    };
    let sign_in = core::source::PluginSignInChoice {
        id: "notes-source".into(),
        name: "Example Notes".into(),
        account: "Example account".into(),
        revision: "00000000-0000-4000-8000-000000000002".into(),
        approval: "folder-approval".into(),
        settings: Default::default(),
        secret_fields: vec!["token".into()],
    };
    let queued = core::AutomationRunAgain::Queued(Box::new(core::AutomationRun {
        id: "automation-run".into(),
        automation_id: "automation".into(),
        automation_name: "Review notes".into(),
        event: None,
        ticket: None,
        definition: core::AutomationDefinition {
            name: "Review notes".into(),
            ..Default::default()
        },
        status: core::AutomationRunStatus::Queued,
        reason: None,
        needs_you: false,
        answer: None,
        automation_deleted: false,
        created_at: "2026-12-15T12:00:00Z".into(),
        started_at: None,
        ended_at: None,
        steps: Vec::new(),
    }));
    let review = core::AutomationRunAgain::Review {
        connector_effects: vec![core::connector_calls::AutomationConnectorEffect {
            id: "call".into(),
            connector: "plugin:example:notes".into(),
            tool: "update_note".into(),
            target: "Example note".into(),
            link: None,
            confirmed: false,
        }],
    };
    Ok(json!({
        "directory": serde_json::to_value([built_in, folder])?,
        "signIns": serde_json::to_value([Some(sign_in), None])?,
        "runAgain": { "queued": serde_json::to_value(queued)?, "review": serde_json::to_value(review)? },
    }))
}

fn export_wire_fixtures(folder: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let ticket_patch = |project_id| core::TicketPatch {
        project_id,
        expected_status_history_number: Some(4_294_967_296),
        ..Default::default()
    };
    let omitted = serde_json::to_value(ticket_patch(None))?;
    let cleared = serde_json::to_value(ticket_patch(Some(None)))?;
    let set = serde_json::to_value(ticket_patch(Some(Some("project-id".into()))))?;
    assert!(omitted.get("project_id").is_none());
    assert_eq!(cleared.get("project_id"), Some(&serde_json::Value::Null));
    assert_eq!(set["project_id"], "project-id");

    let plan_event = serde_json::to_value(core::PlanFeedEntry::Automatic {
        event: core::PlanEvent {
            id: "event-id".into(),
            plan_id: "plan-id".into(),
            occurred_at: "2026-12-15T12:00:00Z".into(),
            editing_agent: None,
            change: core::PlanEventChange::PlanSpecChanged {
                from: Some("original-spec-id".into()),
                to: None,
                to_heading: None,
            },
        },
    })?;
    assert_eq!(plan_event["event"]["kind"], "plan_spec_changed");
    assert!(plan_event["event"].get("change").is_none());

    let new_chat = json!({
        "command_id": "00000000-0000-0000-0000-000000000001",
        "harness_id": "codex",
        "folder": null,
        "links": [],
        "message": "Start here",
    });
    let input = serde_json::from_value::<chats::NewChatInput>(new_chat.clone())?;
    assert!(input.attachments.is_empty());

    let harness_snapshot = serde_json::to_value(chats::HarnessSnapshotView {
        seq: 3,
        target_seq: 2,
        harness_id: "codex",
        account_id: None,
        status: None,
        usage: Some(chats::TargetUsageView {
            generation: 1,
            usage: ticketd_chat_host::HarnessUsage {
                state: ticketd_chat_host::UsageState::Unavailable,
                identity: Some("opaque-id".into()),
                account: None,
                plan: None,
                read_at: Some(1_700_000_000),
                windows: Vec::new(),
            },
            previous: Some(ticketd_chat_host::HarnessUsage {
                state: ticketd_chat_host::UsageState::Reported,
                identity: Some("opaque-id".into()),
                account: None,
                plan: None,
                read_at: Some(1_699_999_900),
                windows: vec![ticketd_chat_host::UsageWindow {
                    label: "Session".into(),
                    used_percent: 25.0,
                    resets_at: Some(1_700_003_600),
                    scope: Some(ticketd_chat_host::UsageScope::Account),
                }],
            }),
        }),
        catalog: chats::TargetCatalogView {
            options: Some(chat_reports::HarnessOptionsView {
                harness_id: "codex".into(),
                models: vec![chat_reports::ModelChoiceView {
                    model: chat_reports::SettingOptionView {
                        id: "model-default".into(),
                        label: "Default".into(),
                        description: None,
                        is_default: true,
                        resolved: None,
                        permission: None,
                        allowed: true,
                    },
                    efforts: vec![chat_reports::SettingOptionView {
                        id: "medium".into(),
                        label: "Medium".into(),
                        description: None,
                        is_default: true,
                        resolved: None,
                        permission: None,
                        allowed: true,
                    }],
                    runs_as: None,
                }],
                permission: None,
                unavailable: None,
            }),
            error: None,
            stale: true,
            version: Some("0.177.4".into()),
        },
        paused: false,
        removed: false,
    })?;

    let fixtures = json!({
        "ticketPatch": { "omitted": omitted, "cleared": cleared, "set": set },
        "planEvent": plan_event,
        "newChat": new_chat,
        "harnessSnapshot": harness_snapshot,
        "plugins": plugin_wire_fixtures()?,
    });
    fs::write(
        folder.join("wire-fixtures.json"),
        format!("{}\n", serde_json::to_string_pretty(&fixtures)?),
    )?;
    Ok(())
}

#[test]
fn desktop_bindings_match_rust_wire_types() -> Result<(), Box<dyn std::error::Error>> {
    let generated = tempfile::tempdir()?;
    let config = Config::default()
        .with_large_int("number")
        .with_out_dir(generated.path());
    export_bindings(&config)?;
    export_plugin_connector_ids(generated.path())?;
    export_wire_fixtures(generated.path())?;
    let checked_in = Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/lib/api/bindings");
    let expected = bindings(generated.path(), generated.path())?;
    let mut actual = bindings(&checked_in, &checked_in)?;
    if std::env::var("TICKETD_UPDATE_DESKTOP_BINDINGS").as_deref() == Ok("1") {
        for old in actual.keys().filter(|file| !expected.contains_key(*file)) {
            fs::remove_file(checked_in.join(old))?;
        }
        for (file, contents) in &expected {
            let destination = checked_in.join(file);
            if let Some(parent) = destination.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(destination, contents)?;
        }
        actual = bindings(&checked_in, &checked_in)?;
    }
    assert!(!expected.is_empty(), "The desktop exported no bindings");
    let drift: BTreeSet<_> = actual
        .keys()
        .chain(expected.keys())
        .filter(|file| expected.get(*file) != actual.get(*file))
        .collect();
    assert!(
        drift.is_empty(),
        "Desktop bindings differ in {drift:?}. Run with TICKETD_UPDATE_DESKTOP_BINDINGS=1 to regenerate."
    );
    Ok(())
}
