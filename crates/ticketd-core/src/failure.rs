//! What kind of failure an [`Error`] is, so an interface chooses its words and
//! its next step by kind instead of reading the message. The message (and its
//! underlying cause) is kept for "Details"; the kind decides everything else.

use crate::Error;
use crate::drive::DriveErrorKind;
use crate::sync::remote::RemoteError;

/// The stable kinds the interfaces act on. Most failures are `Failed`: their
/// message was written for people and is shown as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    /// The workspace can be read but not written (a read-only file, folder or volume).
    WorkspaceReadOnly,
    /// The workspace file cannot be opened or read (moved, unreadable, damaged).
    WorkspaceUnreadable,
    /// Another ticketd operation holds the workspace.
    WorkspaceLocked,
    /// Opening or reading the installed replacement failed.
    InstalledWorkspaceUnavailable,
    /// The disk holding the workspace or a remote storage is full.
    DiskFull,
    /// The worktree volume is below the admission threshold after cleanup.
    DiskNearlyFull,
    /// The named record or file does not exist.
    NotFound,
    /// The change would make a ticket depend on, duplicate or contain itself.
    Cycle,
    /// The record changed elsewhere, or a request was reused for different content.
    Conflict,
    /// The Project must be reactivated before it can receive a new assignment.
    ProjectArchived,
    /// A recorded checkout must be selected with its verified ID.
    WorktreeSelectionRequired,
    /// A published upload folder is damaged; its bytes were kept and it needs repair or removal.
    DamagedUpload,
    /// A file is larger than the workspace upload limit.
    TooLarge,
    /// An account must be connected or reconnected first.
    NotSignedIn,
    /// A service cannot be reached.
    Offline,
    /// Any other failure; its message says what happened.
    Failed,
}

impl FailureKind {
    /// The wire code the desktop bridge sends.
    pub fn code(self) -> &'static str {
        match self {
            Self::WorkspaceReadOnly => "workspace_read_only",
            Self::WorkspaceUnreadable => "workspace_unreadable",
            Self::WorkspaceLocked => "workspace_locked",
            Self::InstalledWorkspaceUnavailable => "installed_workspace_unavailable",
            Self::DiskFull => "disk_full",
            Self::DiskNearlyFull => "disk_nearly_full",
            Self::NotFound => "not_found",
            Self::Cycle => "cycle",
            Self::Conflict => "conflict",
            Self::ProjectArchived => "project_archived",
            Self::WorktreeSelectionRequired => "worktree_selection_required",
            Self::DamagedUpload => "damaged_upload",
            Self::TooLarge => "too_large",
            Self::NotSignedIn => "not_signed_in",
            Self::Offline => "offline",
            Self::Failed => "failed",
        }
    }

    /// Whether the failure is about the whole workspace rather than one change.
    pub fn is_workspace(self) -> bool {
        matches!(
            self,
            Self::WorkspaceReadOnly
                | Self::WorkspaceUnreadable
                | Self::WorkspaceLocked
                | Self::DiskFull
        )
    }
}

impl Error {
    /// The specific error variant for structured diagnostics. Recovery still uses `kind`.
    pub fn diagnostic_name(&self) -> &'static str {
        match self {
            Self::ConnectorSignIn(error) => error.code(),
            Self::ActivityNotFound(_) => "activity_not_found",
            Self::AgentMemoryNotFound(_) => "agent_memory_not_found",
            Self::InvalidAgentMemory(_) => "invalid_agent_memory",
            Self::NoHomeChat => "no_home_chat",
            Self::MemoryPrivate => "memory_private",
            Self::ProfileNeedsApproval => "profile_needs_approval",
            Self::DiscussionNotFound(_) => "discussion_not_found",
            Self::ChangeNotVerified(_) => "change_not_verified",
            Self::ChangeTargetNotAvailable => "change_target_not_available",
            Self::CommentNotFound(_) => "comment_not_found",
            Self::EmptyComment => "empty_comment",
            Self::CommentTooLong => "comment_too_long",
            Self::SelectionNotFound => "selection_not_found",
            Self::SelectionAmbiguous => "selection_ambiguous",
            Self::SelectionTooLong => "selection_too_long",
            Self::FileLocation(_) => "file_location",
            Self::AlreadyLocal(_) => "already_local",
            Self::AmbiguousProject(_) => "ambiguous_project",
            Self::Artifact(_) => "artifact",
            Self::Attachment(_) => "attachment",
            Self::AutomationAgentInUse(_) => "automation_agent_in_use",
            Self::AutomationAgentNotFound(_) => "automation_agent_not_found",
            Self::AutomationNotFound(_) => "automation_not_found",
            Self::AutomationRun(_) => "automation_run",
            Self::AutomationRunAutomationDeleted => "automation_run_automation_deleted",
            Self::AutomationRunNotFound(_) => "automation_run_not_found",
            Self::AutomationUnfinished(_) => "automation_unfinished",
            Self::Backup(_) => "backup",
            Self::BatchNamed { .. } => "batch_named",
            Self::BatchOperation { .. } => "batch_operation",
            Self::Chat(_) => "chat",
            Self::ChatJournal(_) => "chat_journal",
            Self::ChatJournalBackupRecovery { .. } => "chat_journal_backup_recovery",
            Self::ChatJournalUnavailable { .. } => "chat_journal_unavailable",
            Self::ChatNotFound(_) => "chat_not_found",
            Self::ChatSubmissionUnresolved(_) => "chat_submission_unresolved",
            Self::ChatTrashed(_) => "chat_trashed",
            Self::ChatHandoverPending(_) => "chat_handover_pending",
            Self::HandoverWaits { .. } => "handover_waits",
            Self::RestartScheduled { .. } => "restart_scheduled",
            Self::CheckoutNotRegistered(_) => "checkout_not_registered",
            Self::CheckoutTaken(_) => "checkout_taken",
            Self::ConflictingActivitySupport => "conflicting_activity_support",
            Self::ConnectSourceChanged => "connect_source_changed",
            Self::DamagedUpload { .. } => "damaged_upload",
            Self::Database(_) => "database",
            Self::DependencyCycle { .. } => "dependency_cycle",
            Self::DependencyReviewChanged => "dependency_review_changed",
            Self::DependencyReviewMode(_) => "dependency_review_mode",
            Self::DependencySelf(_) => "dependency_self",
            Self::DevWorkspaceMigrationBlocked { .. } => "dev_workspace_migration_blocked",
            Self::Directory(_) => "directory",
            Self::DocumentChanged(_) => "document_changed",
            Self::DocumentNotFound(_) => "document_not_found",
            Self::DocumentTrashed(_) => "document_trashed",
            Self::Drive(_) => "drive",
            Self::DuplicateCanonicalUnresolved(_) => "duplicate_canonical_unresolved",
            Self::DuplicateCycle => "duplicate_cycle",
            Self::DuplicateDependencies => "duplicate_dependencies",
            Self::DuplicateNeedsCanonical => "duplicate_needs_canonical",
            Self::EmptyActivityBrief => "empty_activity_brief",
            Self::EmptyPlanName => "empty_plan_name",
            Self::EmptyProject => "empty_project",
            Self::InvalidToday(_) => "invalid_today",
            Self::TodayUndoChanged => "today_undo_changed",
            Self::EmptyRequestId => "empty_request_id",
            Self::EmptyTag => "empty_tag",
            Self::EmptyTitle => "empty_title",
            Self::EmptyNote => "empty_note",
            Self::NoteNotFound(_) => "note_not_found",
            Self::BoardNotFound(_) => "board_not_found",
            Self::ScratchpadPermanent => "scratchpad_permanent",
            Self::NotesNotOnOneBoard => "notes_not_on_one_board",
            Self::NoteChanged => "note_changed",
            Self::UndoRequiresDesktop => "undo_requires_desktop",
            Self::UnknownNoteColor(_) => "unknown_note_color",
            Self::EvidenceNotFound(_) => "evidence_not_found",
            Self::ExternalContent { .. } => "external_content",
            Self::ExternalStatus { .. } => "external_status",
            Self::FileExists(_) => "file_exists",
            Self::FixedInstructionsTitle => "fixed_instructions_title",
            Self::InboxEntryNotFound(_) => "inbox_entry_not_found",
            Self::InstalledWorkspaceUnavailable { .. } => "installed_workspace_unavailable",
            Self::InstructionTargetChanged => "instruction_target_changed",
            Self::InstructionsRequireDesktop => "instructions_require_desktop",
            Self::AgentHomeChanged => "agent_home_changed",
            Self::Advice(_) => "advice",
            Self::InvalidAgent(_) => "invalid_agent",
            Self::InvalidAutomation(_) => "invalid_automation",
            Self::InvalidAutomationAgent(_) => "invalid_automation_agent",
            Self::ProposalNotFound(_) => "proposal_not_found",
            Self::ProposalDecided => "proposal_decided",
            Self::ProposalChanged => "proposal_changed",
            Self::InvalidProposal(_) => "invalid_proposal",
            Self::RevisionNotFound(_) => "revision_not_found",
            Self::InvalidBatch(_) => "invalid_batch",
            Self::InvalidChatLinkTarget(_) => "invalid_chat_link_target",
            Self::InvalidCheckoutPath => "invalid_checkout_path",
            Self::InvalidEvidence(_) => "invalid_evidence",
            Self::InvalidGraphRequest(_) => "invalid_graph_request",
            Self::InvalidHierarchy => "invalid_hierarchy",
            Self::InvalidInstructionMode(_) => "invalid_instruction_mode",
            Self::InvalidProjectRemote => "invalid_project_remote",
            Self::InvalidReminderTime(_) => "invalid_reminder_time",
            Self::InvalidTag { .. } => "invalid_tag",
            Self::ProjectStatus(_) => "invalid_project_status",
            Self::AssignedAgent(_) => "invalid_assigned_agent",
            Self::TicketField(_) => "invalid_ticket_field",
            Self::InvalidTicketTagDescription { .. } => "invalid_ticket_tag_description",
            Self::InvalidTicketTagGlyph => "invalid_ticket_tag_glyph",
            Self::InvalidTicketTagGroupName { .. } => "invalid_ticket_tag_group_name",
            Self::InvalidTicketTagImage => "invalid_ticket_tag_image",
            Self::InvalidTicketTagMove => "invalid_ticket_tag_move",
            Self::InvalidTicketTagMoveChoices => "invalid_ticket_tag_move_choices",
            Self::LegacyEffortWorkspace => "legacy_effort_workspace",
            Self::Migration { .. } => "migration",
            Self::MissingRelatedTicket => "missing_related_ticket",
            Self::NewerSchema(_) => "newer_schema",
            Self::UnknownWorkspaceMigration(_) => "unknown_workspace_migration",
            Self::NoCheckoutFolder(_) => "no_checkout_folder",
            Self::NoDataDirectory => "no_data_directory",
            Self::NoReminder(_) => "no_reminder",
            Self::NotFound(_) => "not_found",
            Self::NotSynchronized(_) => "not_synchronized",
            Self::NotWorkflowGuide(_) => "not_workflow_guide",
            Self::Path(_) => "path",
            Self::PlanArchived => "plan_archived",
            Self::PlanNameTooLong(_) => "plan_name_too_long",
            Self::PlanNotFound(_) => "plan_not_found",
            Self::PreMigrationBackup { .. } => "pre_migration_backup",
            Self::ProjectAlreadyHasRemote(_) => "project_already_has_remote",
            Self::ProjectArchived(_) => "project_archived",
            Self::ProjectCheckoutRequired(_) => "project_checkout_required",
            Self::ProjectNotFound(_) => "project_not_found",
            Self::ProjectRemoteRequired(_) => "project_remote_required",
            Self::ProjectRemoteTaken { .. } => "project_remote_taken",
            Self::ProjectSourceHostMismatch { .. } => "project_source_host_mismatch",
            Self::ProjectSourceNotConnected { .. } => "project_source_not_connected",
            Self::Publication(_) => "publication",
            Self::RelationshipSelfLink => "relationship_self_link",
            Self::Remote(_) => "remote",
            Self::RequestConflict(_) => "request_conflict",
            Self::Restore { .. } => "restore",
            Self::RestoreInstalled { .. } => "restore_installed",
            Self::RestoreLock { .. } => "restore_lock",
            Self::ReviewSameTicket => "review_same_ticket",
            Self::SafetyCopy { .. } => "safety_copy",
            Self::Serialization(_) => "serialization",
            Self::SnoozeNotLater { .. } => "snooze_not_later",
            Self::Source(_) => "source",
            Self::SourceAvailable { .. } => "source_available",
            Self::SourceRepositoryNotListed(_) => "source_repository_not_listed",
            Self::Sync(_) => "sync",
            Self::SyncFile(_) | Self::SyncFileFromNewer(_) => "sync_file",
            Self::SyncFileIdentityCollision => "sync_file_identity_collision",
            Self::SyncReviewChanged => "sync_review_changed",
            Self::TagBecameGroupChoice => "tag_became_group_choice",
            Self::TicketChanged(_) => "ticket_changed",
            Self::TicketType(_) => "ticket_type",
            Self::Template(_) => "template",
            Self::TicketTagGroupNameTaken(_) => "ticket_tag_group_name_taken",
            Self::TicketTagGroupNotFound => "ticket_tag_group_not_found",
            Self::TicketTagGroupOrderChanged => "ticket_tag_group_order_changed",
            Self::TicketTagGroupRenamed(_) => "ticket_tag_group_renamed",
            Self::TicketTagGroupRestoreConflict(_) => "ticket_tag_group_restore_conflict",
            Self::TicketTagGroupValueChanged(_) => "ticket_tag_group_value_changed",
            Self::TicketTagMoveMembershipChanged => "ticket_tag_move_membership_changed",
            Self::TicketTagMoveReviewChanged => "ticket_tag_move_review_changed",
            Self::TicketTagMoveUndoChanged(_) => "ticket_tag_move_undo_changed",
            Self::TicketTagNameTaken(_) => "ticket_tag_name_taken",
            Self::TicketTagNotFound => "ticket_tag_not_found",
            Self::TicketTagNotInGroup => "ticket_tag_not_in_group",
            Self::TitleNotOneLine => "title_not_one_line",
            Self::TitleTooLong(_) => "title_too_long",
            Self::TopicInstructionsAlreadyExist { .. } => "topic_instructions_already_exist",
            Self::Trashed(_) => "trashed",
            Self::UnknownInstructionTopic(_) => "unknown_instruction_topic",
            Self::UploadLimit { .. } => "upload_limit",
            Self::UploadLock { .. } => "upload_lock",
            Self::WorkspaceUnavailable { .. } => "workspace_unavailable",
            Self::Worktree(_) => "worktree",
            Self::WorktreeDiskNearlyFull { .. } => "disk_nearly_full",
            Self::WorktreeSelectionRequired => "worktree_selection_required",
        }
    }

    /// The stable failure code sent to the desktop interface.
    pub fn bridge_code(&self) -> &'static str {
        match self {
            Self::TicketType(_) => "ticket_type",
            Self::Template(_) => "template",
            Self::TicketField(_) => "invalid_ticket_field",
            Self::BatchOperation { .. } => "batch_operation",
            Self::DependencyReviewChanged
            | Self::SyncReviewChanged
            | Self::TicketTagMoveMembershipChanged
            | Self::TicketTagMoveReviewChanged => "review_changed",
            Self::DependencyReviewMode(_) => "review_mode",
            Self::InvalidProjectRemote => "invalid_project_remote",
            Self::ProjectRemoteTaken { .. } => "project_remote_taken",
            Self::ProjectCheckoutRequired(_) => "project_checkout_required",
            Self::SourceRepositoryNotListed(_) => "source_repository_not_listed",
            Self::ProjectSourceHostMismatch { .. } => "project_source_host_mismatch",
            Self::AutomationRunAutomationDeleted => "automation_run_automation_deleted",
            Self::AutomationUnfinished(_) => "automation_unfinished",
            Self::ConnectorSignIn(error) => error.code(),
            Self::Source(error) => error.code(),
            Self::Publication(error) => error.code(),
            other => other.kind().code(),
        }
    }

    /// The kind of this failure. A batch or a reopen reports the kind of its cause.
    pub fn kind(&self) -> FailureKind {
        match self {
            Self::WorkspaceUnavailable { source, .. } => match source.kind() {
                kind if kind.is_workspace() => kind,
                _ => FailureKind::WorkspaceUnreadable,
            },
            Self::BatchOperation { source, .. }
            | Self::BatchNamed { source, .. }
            | Self::SafetyCopy { source }
            | Self::ChatJournalUnavailable { source }
            | Self::ChatJournalBackupRecovery { source } => source.kind(),
            Self::PreMigrationBackup { source, .. } => match source.kind() {
                kind if kind.is_workspace() => kind,
                _ => FailureKind::Failed,
            },
            Self::Restore { source, .. }
            | Self::RestoreInstalled { source, .. }
            | Self::Migration { source, .. } => match source.kind() {
                kind if kind.is_workspace() => kind,
                _ => FailureKind::Failed,
            },
            Self::RestoreLock { .. } | Self::UploadLock { .. } => FailureKind::WorkspaceLocked,
            Self::InstalledWorkspaceUnavailable { .. } => {
                FailureKind::InstalledWorkspaceUnavailable
            }
            Self::Database(error) => database_kind(error),
            Self::Directory(error) => io_kind(error),
            Self::Drive(error) => match error.kind {
                DriveErrorKind::Unconfigured | DriveErrorKind::Reauthorize => {
                    FailureKind::NotSignedIn
                }
                DriveErrorKind::Offline => FailureKind::Offline,
                DriveErrorKind::Missing | DriveErrorKind::InaccessibleOrMissing => {
                    FailureKind::NotFound
                }
                DriveErrorKind::SelectFile
                | DriveErrorKind::PermissionDenied
                | DriveErrorKind::RateLimited
                | DriveErrorKind::Unsupported
                | DriveErrorKind::InvalidResponse
                | DriveErrorKind::Cancelled
                | DriveErrorKind::Uncertain => FailureKind::Failed,
            },
            Self::Remote(error) => match error {
                RemoteError::Unauthorized => FailureKind::NotSignedIn,
                RemoteError::Offline => FailureKind::Offline,
                RemoteError::StorageFull => FailureKind::DiskFull,
                RemoteError::FolderMissing
                | RemoteError::NotFound
                | RemoteError::BucketMissing(_) => FailureKind::NotFound,
                RemoteError::PreconditionFailed { .. } => FailureKind::Conflict,
                RemoteError::RateLimited { .. }
                | RemoteError::ServiceChanged(_)
                | RemoteError::CliUnavailable(_)
                | RemoteError::Other(_) => FailureKind::Failed,
            },
            Self::UploadLimit { .. } => FailureKind::TooLarge,
            Self::DamagedUpload { .. } => FailureKind::DamagedUpload,
            Self::ProjectArchived(_) => FailureKind::ProjectArchived,
            Self::WorktreeSelectionRequired => FailureKind::WorktreeSelectionRequired,
            Self::WorktreeDiskNearlyFull { .. } => FailureKind::DiskNearlyFull,
            Self::TicketChanged(_)
            | Self::TicketTagGroupValueChanged(_)
            | Self::TagBecameGroupChoice
            | Self::TicketTagGroupRenamed(_)
            | Self::TicketTagGroupOrderChanged
            | Self::TicketTagGroupRestoreConflict(_)
            | Self::TicketTagMoveReviewChanged
            | Self::TicketTagMoveMembershipChanged
            | Self::TicketTagMoveUndoChanged(_)
            | Self::TicketTagNotInGroup
            | Self::DocumentChanged(_)
            | Self::NoteChanged
            | Self::UndoRequiresDesktop
            | Self::NotesNotOnOneBoard
            | Self::InstructionTargetChanged
            | Self::TopicInstructionsAlreadyExist { .. }
            | Self::TodayUndoChanged
            | Self::RequestConflict(_)
            | Self::ChatHandoverPending(_)
            | Self::HandoverWaits { .. }
            | Self::RestartScheduled { .. }
            | Self::ConnectSourceChanged
            | Self::ProjectAlreadyHasRemote(_)
            | Self::ProjectCheckoutRequired(_)
            | Self::SourceRepositoryNotListed(_) => FailureKind::Conflict,
            Self::NotFound(_)
            | Self::DocumentNotFound(_)
            | Self::NoteNotFound(_)
            | Self::BoardNotFound(_)
            | Self::ChatNotFound(_)
            | Self::PlanNotFound(_)
            | Self::TicketTagGroupNotFound
            | Self::TicketTagNotFound
            | Self::ProjectNotFound(_)
            | Self::EvidenceNotFound(_)
            | Self::ActivityNotFound(_)
            | Self::AgentMemoryNotFound(_)
            | Self::DiscussionNotFound(_)
            | Self::ChangeNotVerified(_)
            | Self::ChangeTargetNotAvailable
            | Self::CommentNotFound(_)
            | Self::AutomationAgentNotFound(_)
            | Self::AutomationNotFound(_)
            | Self::AutomationRunNotFound(_)
            | Self::ProposalNotFound(_)
            | Self::RevisionNotFound(_)
            | Self::InboxEntryNotFound(_) => FailureKind::NotFound,
            Self::DependencyCycle { .. }
            | Self::DependencySelf(_)
            | Self::DuplicateCycle
            | Self::InvalidHierarchy
            | Self::RelationshipSelfLink
            | Self::ReviewSameTicket => FailureKind::Cycle,
            Self::ConnectorSignIn(_)
            | Self::Artifact(_)
            | Self::Attachment(_)
            | Self::AgentHomeChanged
            | Self::Advice(_)
            | Self::InvalidAgent(_)
            | Self::ProposalDecided
            | Self::ProposalChanged
            | Self::InvalidProposal(_)
            | Self::InvalidAutomationAgent(_)
            | Self::InvalidAgentMemory(_)
            | Self::NoHomeChat
            | Self::MemoryPrivate
            | Self::ProfileNeedsApproval
            | Self::AutomationAgentInUse(_)
            | Self::AutomationRun(_)
            | Self::AutomationRunAutomationDeleted
            | Self::InvalidAutomation(_)
            | Self::AutomationUnfinished(_)
            | Self::ChatTrashed(_)
            | Self::ChatSubmissionUnresolved(_)
            | Self::Chat(_)
            | Self::InvalidChatLinkTarget(_)
            | Self::Worktree(_)
            | Self::Backup(_)
            | Self::LegacyEffortWorkspace
            | Self::Serialization(_)
            | Self::InvalidBatch(_)
            | Self::EmptyComment
            | Self::CommentTooLong
            | Self::SelectionNotFound
            | Self::SelectionAmbiguous
            | Self::SelectionTooLong
            | Self::FileLocation(_)
            | Self::InvalidReminderTime(_)
            | Self::NoReminder(_)
            | Self::SnoozeNotLater { .. }
            | Self::InvalidGraphRequest(_)
            | Self::EmptyPlanName
            | Self::PlanNameTooLong(_)
            | Self::AmbiguousProject(_)
            | Self::CheckoutTaken(_)
            | Self::CheckoutNotRegistered(_)
            | Self::InvalidCheckoutPath
            | Self::EmptyProject
            | Self::InvalidProjectRemote
            | Self::ProjectRemoteTaken { .. }
            | Self::ProjectRemoteRequired(_)
            | Self::ProjectSourceHostMismatch { .. }
            | Self::ProjectSourceNotConnected { .. }
            | Self::DuplicateDependencies
            | Self::DuplicateNeedsCanonical
            | Self::DuplicateCanonicalUnresolved(_)
            | Self::DependencyReviewChanged
            | Self::SyncReviewChanged
            | Self::DependencyReviewMode(_)
            | Self::PlanArchived
            | Self::EmptyTag
            | Self::InvalidTag { .. }
            | Self::ProjectStatus(_)
            | Self::AssignedAgent(_)
            | Self::TicketField(_)
            | Self::InvalidTicketTagGroupName { .. }
            | Self::InvalidTicketTagDescription { .. }
            | Self::InvalidTicketTagGlyph
            | Self::InvalidTicketTagImage
            | Self::TicketTagGroupNameTaken(_)
            | Self::TicketTagNameTaken(_)
            | Self::TicketType(_)
            | Self::Template(_)
            | Self::InvalidTicketTagMoveChoices
            | Self::InvalidTicketTagMove
            | Self::InvalidToday(_)
            | Self::EmptyRequestId
            | Self::Trashed(_)
            | Self::DocumentTrashed(_)
            | Self::NotWorkflowGuide(_)
            | Self::FixedInstructionsTitle
            | Self::InstructionsRequireDesktop
            | Self::UnknownInstructionTopic(_)
            | Self::InvalidInstructionMode(_)
            | Self::MissingRelatedTicket
            | Self::EmptyTitle
            | Self::EmptyNote
            | Self::UnknownNoteColor(_)
            | Self::ScratchpadPermanent
            | Self::TitleNotOneLine
            | Self::TitleTooLong(_)
            | Self::InvalidEvidence(_)
            | Self::ConflictingActivitySupport
            | Self::EmptyActivityBrief
            | Self::ExternalContent { .. }
            | Self::ExternalStatus { .. }
            | Self::NotSynchronized(_)
            | Self::AlreadyLocal(_)
            | Self::SourceAvailable { .. }
            | Self::Source(_)
            | Self::Publication(_)
            | Self::NoDataDirectory
            | Self::FileExists(_)
            | Self::NoCheckoutFolder(_)
            | Self::Path(_)
            | Self::SyncFile(_)
            | Self::SyncFileFromNewer(_)
            | Self::SyncFileIdentityCollision
            | Self::Sync(_)
            | Self::NewerSchema(_)
            | Self::UnknownWorkspaceMigration(_)
            | Self::DevWorkspaceMigrationBlocked { .. }
            | Self::ChatJournal(_) => FailureKind::Failed,
        }
    }
}

fn database_kind(error: &rusqlite::Error) -> FailureKind {
    use rusqlite::ErrorCode;
    let rusqlite::Error::SqliteFailure(failure, _) = error else {
        return FailureKind::Failed;
    };
    match failure.code {
        ErrorCode::ReadOnly => FailureKind::WorkspaceReadOnly,
        ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked => FailureKind::WorkspaceLocked,
        ErrorCode::DiskFull => FailureKind::DiskFull,
        ErrorCode::CannotOpen
        | ErrorCode::NotADatabase
        | ErrorCode::DatabaseCorrupt
        | ErrorCode::PermissionDenied => FailureKind::WorkspaceUnreadable,
        _ => FailureKind::Failed,
    }
}

fn io_kind(error: &std::io::Error) -> FailureKind {
    use std::io::ErrorKind;
    match error.kind() {
        // Directory errors come from creating or writing workspace files, so a
        // refused permission means the workspace cannot be written.
        ErrorKind::ReadOnlyFilesystem | ErrorKind::PermissionDenied => {
            FailureKind::WorkspaceReadOnly
        }
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => FailureKind::DiskFull,
        _ => FailureKind::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sqlite(code: std::ffi::c_int) -> Error {
        Error::Database(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(code),
            Some("raw".into()),
        ))
    }

    #[test]
    fn a_pre_migration_backup_failure_reports_the_kind_of_its_cause() {
        let failed = |source: Error| Error::PreMigrationBackup {
            workspace: "w.db".into(),
            source: std::sync::Arc::new(source),
        };
        let full = failed(Error::Directory(std::io::ErrorKind::StorageFull.into()));
        assert_eq!(full.kind().code(), "disk_full");
        assert!(
            full.to_string()
                .contains("cannot create a pre-migration backup for w.db")
        );
        assert_eq!(
            failed(sqlite(rusqlite::ffi::SQLITE_FULL)).kind(),
            FailureKind::DiskFull
        );
        assert_eq!(failed(Error::Path("x".into())).kind(), FailureKind::Failed);
        // Waiting for another process's migration is not a failed backup.
        assert_eq!(
            Error::Backup("timed out".into()).kind(),
            FailureKind::Failed
        );
        // Contention on `.uploads.lock` during pre-migration backup reports `workspace_locked`.
        let upload_locked = failed(Error::UploadLock {
            source: std::io::ErrorKind::WouldBlock.into(),
        });
        assert_eq!(upload_locked.kind(), FailureKind::WorkspaceLocked);
        assert_eq!(upload_locked.kind().code(), "workspace_locked");
        assert!(
            upload_locked.to_string().to_lowercase().contains("upload"),
            "{upload_locked}"
        );
    }

    #[test]
    fn storage_failures_name_the_workspace_state() {
        assert_eq!(
            sqlite(rusqlite::ffi::SQLITE_READONLY).kind().code(),
            "workspace_read_only"
        );
        assert_eq!(
            sqlite(rusqlite::ffi::SQLITE_BUSY).kind().code(),
            "workspace_locked"
        );
        assert_eq!(
            sqlite(rusqlite::ffi::SQLITE_FULL).kind().code(),
            "disk_full"
        );
        assert_eq!(
            sqlite(rusqlite::ffi::SQLITE_CANTOPEN).kind().code(),
            "workspace_unreadable"
        );
        // A batch reports its cause, and the message keeps the raw text.
        let batch = Error::BatchOperation {
            index: 2,
            source: Box::new(sqlite(rusqlite::ffi::SQLITE_READONLY)),
        };
        assert_eq!(batch.kind(), FailureKind::WorkspaceReadOnly);
        assert!(batch.to_string().contains("raw"));
    }

    #[test]
    fn domain_failures_have_their_own_kinds() {
        assert_eq!(Error::NotFound("T-1".into()).kind(), FailureKind::NotFound);
        assert_eq!(
            Error::DependencyCycle {
                blocker: "T-1".into(),
                dependent: "T-2".into(),
                detail: "T-2 already blocks T-1.".into(),
            }
            .kind(),
            FailureKind::Cycle
        );
        assert_eq!(
            Error::TicketChanged("T-1".into()).kind(),
            FailureKind::Conflict
        );
        assert_eq!(
            Error::UploadLimit { limit: 1_048_576 }.kind(),
            FailureKind::TooLarge
        );
        assert_eq!(Error::EmptyTitle.kind(), FailureKind::Failed);
        let damaged = Error::DamagedUpload {
            id: "u-1".into(),
            reason: "unreadable record".into(),
        };
        assert_eq!(damaged.kind(), FailureKind::DamagedUpload);
        assert_eq!(damaged.bridge_code(), "damaged_upload");
    }

    #[test]
    fn diagnostic_names_distinguish_errors_that_share_the_same_recovery() {
        let title = Error::EmptyTitle;
        let brief = Error::EmptyActivityBrief;
        assert_eq!(title.bridge_code(), "failed");
        assert_eq!(brief.bridge_code(), "failed");
        assert_eq!(title.diagnostic_name(), "empty_title");
        assert_eq!(brief.diagnostic_name(), "empty_activity_brief");

        let batch = Error::BatchOperation {
            index: 0,
            source: Box::new(title),
        };
        assert_eq!(batch.bridge_code(), "batch_operation");
        assert_eq!(batch.kind().code(), "failed");
        assert_eq!(batch.diagnostic_name(), "batch_operation");
    }

    #[test]
    fn an_upload_over_the_limit_points_to_the_cli_and_a_smaller_file_not_a_settings_control() {
        let message = Error::UploadLimit { limit: 1_048_576 }.to_string();
        assert!(message.contains("1 MiB"), "{message}");
        assert!(
            message.contains("ticketd attachment limit --bytes <bytes>"),
            "{message}"
        );
        assert!(message.contains("choose a smaller file"), "{message}");
        assert!(!message.contains("Settings"), "{message}");
    }
}
