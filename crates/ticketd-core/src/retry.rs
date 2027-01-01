use crate::format::{ChangeToken::Unchanged, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[Table::omitted(
    "request_outcomes",
    "bookkeeping that makes a retried write return its first result",
    Unchanged,
)]);

use crate::{
    Activity, ActivityPatch, BatchOperation, Document, DocumentPatch, Error, Evidence,
    EvidenceInput, InstructionMode, InstructionTopic, Plan, PlanTicketMove, Project,
    ProjectWorkflowGuideChoice, RelationshipKind, Status, Ticket, TicketChange, TicketPatch,
    Workspace, write_scope,
};
use serde::{Deserialize, Serialize};

// Keep the persisted operation, its preparation policy, and the dispatch together.
macro_rules! write_requests {
    (
        $workspace:ident;
        $(
            $(#[$variant_attr:meta])*
            $([$preparation:ident])?
            $variant:ident $( { $( $(#[$field_attr:meta])* $field:ident: $field_type:ty, )* } )?
            => $handler:expr,
        )*
    ) => {
        /// A request ID covers the entire operation, including attribution, order and all supplied
        /// strings. JSON serialization of this typed request defines equality: array order and exact
        /// strings matter; omitted optional fields deserialize to their defaults. IDs share one
        /// workspace-wide namespace across all operations.
        #[derive(Debug, Clone, Serialize, Deserialize)]
        #[serde(tag = "operation", rename_all = "snake_case")]
        pub enum WriteRequest {
            $(
                $(#[$variant_attr])*
                $variant $( { $( $(#[$field_attr])* $field: $field_type, )* } )?,
            )*
        }

        impl WriteRequest {
            fn preparation(&self) -> WritePreparation {
                match self {
                    $(Self::$variant $( { $($field: _,)* } )? => write_requests!(@preparation $($preparation)?),)*
                }
            }
        }

        impl Workspace {
            fn execute_write(&mut self, request: WriteRequest) -> Result<WriteResult, Error> {
                let $workspace = self;
                Ok(match request {
                    $(WriteRequest::$variant $( { $($field,)* } )? => $handler,)*
                })
            }
        }
    };

    (@preparation $preparation:ident) => { WritePreparation::$preparation };
    (@preparation) => { WritePreparation::Ordinary };
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WritePreparation {
    Ordinary,
    DesktopOnly,
    RequiresId,
    AttachmentFileLock,
}

write_requests! {
    workspace;
    Today {
        action: crate::today::TodayAction,
    } => WriteResult::Today(workspace.apply_today(action)?),
    [RequiresId]
    TodayChangeReminder {
        change: crate::today::TodayReminderChange,
        action: Option<crate::today::TodayAction>,
    } => WriteResult::TodayReminder(workspace.change_today_reminder(change, action)?),
    [RequiresId]
    TodayAddMany {
        targets: Vec<crate::today::TodayTarget>,
        day: Option<crate::today::TodayBucket>,
    } => WriteResult::TodayBatch(workspace.add_today_many(targets, day)?),
    [RequiresId]
    TodayConvert {
        row: String,
        ticket: String,
    } => WriteResult::TodayBatch(workspace.convert_today(&row, &ticket)?),
    [RequiresId]
    TodayUndoMany {
        request_id: String,
    } => WriteResult::TodayBatch(workspace.undo_today_many(&request_id)?),
    RemoveRemoteAttachment {
        id: String,
    } => {
        WriteResult::RemoteAttachmentRemoved(workspace.remove_remote_attachment(&id)?)
    },
    [AttachmentFileLock] QuarantineAttachment {
        id: String,
    } => {
        WriteResult::Attachment(workspace.quarantine_attachment_locked(&id)?)
    },
    [AttachmentFileLock] RestoreAttachment {
        id: String,
    } => {
        WriteResult::Attachment(workspace.restore_attachment_locked(&id)?)
    },
    RenameAttachment {
        id: String,
        display_name: String,
    } => {
        WriteResult::Attachment(workspace.rename_attachment(&id, &display_name)?)
    },
    ImportAttachment {
        source: String,
        display_name: Option<String>,
    } => {
        drop((source, display_name));
        return Err(Error::Attachment(
            "uploads must run outside a database transaction".into(),
        ));
    },
    SetTicketAttachment {
        reference: String,
        attachment_id: String,
        present: bool,
    } => WriteResult::Ticket(workspace.set_ticket_attachment(
        &reference,
        &attachment_id,
        present,
    )?),
    ReplaceTicketAttachment {
        reference: String,
        previous_id: String,
        replacement_id: String,
    } => WriteResult::Ticket(workspace.replace_ticket_attachment(
        &reference,
        &previous_id,
        &replacement_id,
    )?),
    ProposeChange {
        change: crate::ProposedChange,
        #[serde(default)]
        note: String,
        agent: Option<String>,
    } => WriteResult::Proposal(workspace.propose_change(change, &note, agent.as_deref())?),
    CreateTicketFromDocument {
        id: String,
        title: String,
        /// Make the local person follow the new ticket, as the desktop preference asks.
        #[serde(default)]
        follow: bool,
    } => WriteResult::Ticket(
        workspace.create_ticket_from_document_following(&id, &title, follow)?,
    ),
    CreateNote {
        body: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tags: Vec<String>,
    } => WriteResult::Note(workspace.create_note_tagged(&body, tags)?),
    TagNotes {
        ids: Vec<String>,
        tag: String,
        present: bool,
        #[serde(default)]
        restore: bool,
    } => WriteResult::Notes(if restore && present {
        workspace.restore_note_tag(&ids, &tag)?
    } else {
        workspace.tag_notes(&ids, &tag, present)?
    }),
    SetNoteWithdrawn {
        id: String,
        withdrawn: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        was: Option<String>,
    } => {
        workspace.set_note_withdrawn(&id, withdrawn, was.as_deref())?;
        WriteResult::NoteWithdrawn(withdrawn)
    },
    SetNotesTrashed {
        ids: Vec<String>,
        trashed: bool,
    } => {
        workspace.set_notes_trashed(&ids, trashed)?;
        WriteResult::NotesTrashed(trashed)
    },
    SetBoardTrashed {
        id: String,
        trashed: bool,
    } => {
        workspace.set_board_trashed(&id, trashed)?;
        WriteResult::BoardTrashed(trashed)
    },
    SetNoteLink {
        note_id: String,
        record: String,
        linked: bool,
    } => {
        workspace.set_note_link(&note_id, &record, linked)?;
        WriteResult::NoteLinked(linked)
    },
    CreateBoard {
        name: String,
    } => WriteResult::Board(workspace.create_board(&name)?),
    RenameBoard {
        id: String,
        name: String,
    } => {
        workspace.rename_board(&id, &name)?;
        WriteResult::BoardRenamed
    },
    AddNote {
        board_id: String,
        note: crate::NewNote,
    } => WriteResult::Note(workspace.add_note(&board_id, note)?),
    ChangeNotes {
        changes: Vec<crate::NoteChange>,
    } => WriteResult::Notes(workspace.change_notes(changes)?),
    DuplicateNotes {
        ids: Vec<String>,
    } => WriteResult::Notes(workspace.duplicate_notes(&ids)?),
    BoardBatch {
        operations: Vec<crate::BoardOperation>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<String>,
    } => WriteResult::BoardBatch(
        workspace.apply_board_operations(operations, agent.as_deref())?,
    ),
    GroupNotes {
        ids: Vec<String>,
    } => WriteResult::Group(workspace.group_notes(&ids)?),
    RenameGroup {
        board_id: String,
        id: String,
        name: String,
    } => {
        workspace.rename_group(&board_id, &id, &name)?;
        WriteResult::GroupRenamed
    },
    ConnectNotes {
        from: String,
        to: String,
        connected: bool,
    } => {
        workspace.connect_notes(&from, &to, connected)?;
        WriteResult::NotesConnected(connected)
    },
    MoveNotes {
        ids: Vec<String>,
        target: crate::MoveTarget,
    } => WriteResult::NotesMoved(workspace.move_notes(&ids, target)?),
    SetNoteMove {
        moved: crate::NoteMove,
        undone: bool,
    } => {
        workspace.set_note_move(&moved, undone)?;
        WriteResult::NoteMoveSet(undone)
    },
    CreateDocument {
        title: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        summary: Option<String>,
        body: String,
    } => WriteResult::Document(workspace.create_document_with_summary(
        title.as_deref(),
        summary.as_deref(),
        &body,
    )?),
    StartDiscussion {
        source: crate::DiscussionSource,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        selection: Option<crate::NewSelection>,
        body: String,
        agent: Option<String>,
    } => WriteResult::Discussion(workspace.start_discussion(
        &source,
        selection.as_ref(),
        &body,
        agent.as_deref(),
    )?),
    StartFileDiscussion {
        attachment_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        revision_id: Option<String>,
        locator: crate::FileLocator,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_locator: Option<String>,
        body: String,
        agent: Option<String>,
    } => WriteResult::Discussion(workspace.start_file_discussion(
        &attachment_id,
        revision_id.as_deref(),
        &locator,
        expected_locator.as_deref(),
        &body,
        agent.as_deref(),
    )?),
    ReplyToDiscussion {
        id: String,
        parent_id: Option<String>,
        body: String,
        agent: Option<String>,
    } => WriteResult::DiscussionEntry(workspace.reply_to_discussion(
        &id,
        parent_id.as_deref(),
        &body,
        agent.as_deref(),
    )?),
    SetDiscussionResolved {
        id: String,
        resolved: bool,
    } => WriteResult::Discussion(workspace.set_discussion_resolved(&id, resolved)?),
    RelocateDiscussion {
        id: String,
        selection: Option<crate::NewSelection>,
    } => WriteResult::Discussion(workspace.relocate_discussion(&id, selection.as_ref())?),
    RelocateFileDiscussion {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        revision_id: Option<String>,
        locator: crate::FileLocator,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_locator: Option<String>,
    } => WriteResult::Discussion(workspace.relocate_file_discussion(
        &id,
        revision_id.as_deref(),
        &locator,
        expected_locator.as_deref(),
    )?),
    StartArtifactDiscussion {
        artifact_id: String,
        version_id: String,
        member: String,
        locator: crate::FileLocator,
        body: String,
        agent: Option<String>,
    } => WriteResult::Discussion(workspace.start_artifact_discussion(
        &artifact_id,
        &version_id,
        &member,
        &locator,
        &body,
        agent.as_deref(),
    )?),
    RelocateArtifactDiscussion {
        id: String,
        version_id: String,
        member: String,
        locator: crate::FileLocator,
    } => WriteResult::Discussion(workspace.relocate_artifact_discussion(
        &id,
        &version_id,
        &member,
        &locator,
    )?),
    CreateTicketFromDiscussion {
        /// Names this outcome forever: repeating it returns the ticket already made.
        action_id: String,
        discussion_id: String,
        ticket: crate::OutcomeTicket,
    } => WriteResult::Ticket(workspace.create_ticket_from_discussion(
        &action_id,
        &discussion_id,
        &ticket,
    )?),
    [DesktopOnly] CreateWorkflowGuide => {
        WriteResult::Document(workspace.create_workflow_guide()?)
    },
    [DesktopOnly] CreateTopicInstructions {
        topic: InstructionTopic,
    } => {
        WriteResult::Document(workspace.create_topic_instructions(topic)?)
    },
    [DesktopOnly] CreateProjectTopicInstructions {
        project_id: String,
        topic: InstructionTopic,
        #[serde(default)]
        body: String,
        #[serde(default)]
        mode: InstructionMode,
    } => WriteResult::Document(workspace.create_project_topic_instructions(
        &project_id,
        topic,
        &body,
        mode,
    )?),
    [DesktopOnly] SetProjectTopicMode {
        project_id: String,
        topic: InstructionTopic,
        mode: InstructionMode,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_document_id: Option<String>,
    } => WriteResult::Document(workspace.set_project_topic_mode_on(
        &project_id,
        topic,
        mode,
        expected_document_id.as_deref(),
    )?),
    [DesktopOnly] ChooseWorkflowGuide {
        id: Option<String>,
    } => {
        workspace.choose_workflow_guide(id.as_deref())?;
        WriteResult::WorkflowGuideChosen(id)
    },
    [DesktopOnly] ChooseProjectWorkflowGuide {
        project_id: String,
        choice: ProjectWorkflowGuideChoice,
    } => {
        workspace.choose_project_workflow_guide(&project_id, &choice)?;
        WriteResult::ProjectWorkflowGuideChosen(choice)
    },
    [DesktopOnly] StopWorkflowGuide {
        id: String,
    } => {
        workspace.stop_workflow_guide(&id)?;
        WriteResult::WorkflowGuideStopped
    },
    [DesktopOnly] DuplicateWorkflowGuide {
        id: String,
    } => {
        WriteResult::Document(workspace.duplicate_workflow_guide(&id)?)
    },
    [DesktopOnly] TrashWorkflowGuide {
        id: String,
    } => {
        let (was_active, project_ids) = workspace.trash_workflow_guide(&id)?;
        WriteResult::WorkflowGuideTrashed {
            was_active,
            project_ids,
        }
    },
    [DesktopOnly] UndoTrashWorkflowGuide {
        id: String,
        was_active: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        project_ids: Vec<String>,
    } => WriteResult::Document(workspace.undo_trash_workflow_guide(
        &id,
        was_active,
        &project_ids,
    )?),
    ChangeDocument {
        id: String,
        patch: DocumentPatch,
    } => {
        WriteResult::Document(workspace.change_document(&id, patch)?)
    },
    SetDocumentPin {
        id: String,
        pinned: bool,
    } => {
        workspace.set_document_pin(&id, pinned)?;
        WriteResult::Deleted
    },
    SetDocumentTag {
        id: String,
        tag: String,
        present: bool,
    } => {
        workspace.set_document_tag(&id, &tag, present)?;
        WriteResult::Deleted
    },
    KeepDocument {
        id: String,
    } => WriteResult::Document(workspace.keep_document(&id)?),
    SetTicketDocument {
        reference: String,
        document_id: String,
        present: bool,
    } => {
        WriteResult::Ticket(workspace.set_ticket_document(&reference, &document_id, present)?)
    },
    TrashDocument {
        id: String,
    } => {
        WriteResult::Document(workspace.set_document_trashed(&id, true)?)
    },
    RestoreDocument {
        id: String,
    } => {
        WriteResult::Document(workspace.set_document_trashed(&id, false)?)
    },
    AddPlanUpdate {
        plan_id: String,
        brief: String,
        agent: Option<String>,
        details: Option<String>,
        existing_document_id: Option<String>,
    } => WriteResult::PlanUpdate(workspace.add_plan_update(
        &plan_id,
        &brief,
        agent.as_deref(),
        details.as_deref(),
        existing_document_id.as_deref(),
    )?),
    EditPlanUpdate {
        plan_id: String,
        id: String,
        patch: ActivityPatch,
    } => {
        WriteResult::PlanUpdate(workspace.edit_plan_update(&plan_id, &id, patch)?)
    },
    DeletePlanUpdate {
        plan_id: String,
        id: String,
    } => {
        workspace.delete_plan_update(&plan_id, &id)?;
        WriteResult::Deleted
    },
    AddPlanEvidence {
        plan_id: String,
        input: EvidenceInput,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        force_new: bool,
    } => WriteResult::Evidence(workspace.record_plan_evidence(&plan_id, input, force_new)?),
    EditPlanEvidence {
        plan_id: String,
        id: String,
        input: EvidenceInput,
    } => {
        WriteResult::Evidence(workspace.edit_plan_evidence(&plan_id, &id, input)?)
    },
    DeletePlanEvidence {
        plan_id: String,
        id: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        retain_for_undo: bool,
    } => {
        let removed = workspace.remove_plan_evidence(&plan_id, &id)?;
        if retain_for_undo {
            WriteResult::Evidence(removed)
        } else {
            WriteResult::Deleted
        }
    },
    SetPlanAttachment {
        plan_id: String,
        attachment_id: String,
        present: bool,
    } => WriteResult::Plan(workspace.set_plan_attachment(&plan_id, &attachment_id, present)?),
    AddEvidence {
        reference: String,
        input: EvidenceInput,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        force_new: bool,
    } => WriteResult::Evidence(workspace.record_evidence(&reference, input, force_new)?),
    EditEvidence {
        reference: String,
        id: String,
        input: EvidenceInput,
    } => WriteResult::Evidence(workspace.edit_evidence(&reference, &id, input)?),
    DeleteEvidence {
        reference: String,
        id: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        retain_for_undo: bool,
    } => {
        let removed = workspace.remove_evidence(&reference, &id)?;
        if retain_for_undo {
            WriteResult::Evidence(removed)
        } else {
            WriteResult::Deleted
        }
    },
    UndoEvidenceRemoval {
        deletion_request_id: String,
    } => {
        workspace.undo_evidence_removal(&deletion_request_id)?;
        WriteResult::Deleted
    },
    SetReminder {
        reference: String,
        due_at: Option<String>,
    } => {
        workspace.set_desktop_reminder(&reference, due_at.as_deref(), chrono::Local)?;
        WriteResult::Reminder(workspace.reminder(&reference)?)
    },
    SetFollowing {
        reference: String,
        following: bool,
    } => {
        workspace.set_following(&reference, following)?;
        WriteResult::Following(following)
    },
    SetInboxRead {
        ids: Vec<i64>,
        read: bool,
    } => {
        workspace.set_inbox_read(&ids, read)?;
        WriteResult::InboxRead(read)
    },
    SetReviewsDismissed {
        ids: Vec<String>,
        dismissed: bool,
    } => {
        workspace.set_reviews_dismissed(&ids, dismissed)?;
        WriteResult::InboxRead(dismissed)
    },
    CreateTicket {
        title: String,
        project_id: Option<String>,
    } => {
        WriteResult::Ticket(workspace.create_ticket_in_project(&title, project_id.as_deref())?)
    },
    CreateTicketWithContent {
        title: String,
        body: String,
        status: Status,
        project_id: Option<String>,
        plan_id: Option<String>,
        tags: Vec<String>,
        #[serde(default)]
        follow: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        blockers: Vec<String>,
        /// The Project status it starts in, of the same kind as `status`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_status: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ticket_type: Option<String>,
        #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
        fields: std::collections::BTreeMap<String, serde_json::Value>,
    } => {
        let mut tickets = workspace.apply_batch_following(
            vec![
                BatchOperation::Create {
                    name: "new".into(),
                    title,
                    project_id,
                },
                BatchOperation::Change {
                    ticket: "$new".into(),
                    change: Box::new(TicketChange {
                        patch: TicketPatch {
                            body: Some(body),
                            status: Some(status),
                            project_status,
                            ticket_type: ticket_type.map(Some),
                            fields,
                            plan_id: plan_id.map(Some),
                            ..Default::default()
                        },
                        add_tags: tags,
                        add_blockers: blockers,
                        ..Default::default()
                    }),
                },
            ],
            follow,
        )?;
        WriteResult::Ticket(
            tickets
                .pop()
                .ok_or_else(|| Error::InvalidBatch("missing creation result".into()))?,
        )
    },
    [DesktopOnly]
    ChangeSetup {
        request: crate::SetupRequest,
    } => WriteResult::SetupAnswer(workspace.change_setup_in(&request)?),
    [DesktopOnly]
    UndoSetup {
        change: String,
    } => WriteResult::SetupUndone(workspace.undo_setup_in(&change)?),
    [RequiresId]
    ChangeTickets {
        tickets: Vec<String>,
        ticket_type: Option<String>,
    } => WriteResult::ChangedTickets(workspace.change_tickets_in(&crate::ChangeTicketsRequest {
        tickets, ticket_type,
    })?),
    [RequiresId]
    UndoChangeTickets {
        change: String,
    } => WriteResult::UndoneTickets(workspace.undo_change_tickets_in(&change)?),
    ChangeTicket {
        reference: String,
        patch: TicketPatch,
    } => {
        WriteResult::Ticket(workspace.change_ticket(&reference, patch)?)
    },
    TicketChange {
        reference: String,
        change: TicketChange,
    } => {
        WriteResult::Ticket(workspace.apply_ticket_change(&reference, change)?)
    },
    [RequiresId] DecideStep {
        reference: String,
        decision: crate::TakeWorkflowOutcome,
        duplicate: Option<crate::WorkflowDuplicateDecision>,
    } => WriteResult::WorkflowDecision(crate::workflows::outcomes::decide_step(
        workspace, &reference, decision, duplicate,
    )?),
    [RequiresId] UndoDecideStep {
        reference: String,
        decided: String,
    } => WriteResult::Ticket(crate::workflows::outcomes::undo_decide_step(
        workspace, &reference, &decided,
    )?),
    [RequiresId] SendBack {
        reference: String,
        brief: String,
        expected_status_history_number: i64,
    } => WriteResult::SendBack(crate::ticket_change::send_back(
        &workspace.connection,
        &reference,
        &brief,
        expected_status_history_number,
    )?),
    [RequiresId] UndoSendBack {
        reference: String,
        send_request_id: String,
    } => {
        let (sent, _) = crate::ticket_change::saved_send_back(
            &workspace.connection,
            &reference,
            &send_request_id,
        )?;
        WriteResult::Ticket(crate::ticket_change::undo_send_back(
            &workspace.connection,
            &reference,
            sent,
        )?)
    },
    AddTicketTagToGroup {
        group_id: String,
        name: String,
    } => {
        WriteResult::TicketTag(workspace.add_ticket_tag_to_group(&group_id, &name)?)
    },
    [RequiresId] ApplyTicketTagMove {
        change: crate::TicketTagMove,
        basis: String,
        choices: Vec<crate::TicketTagMoveChoice>,
    } => WriteResult::TicketTagMove(crate::ticket_tag_moves::apply(
        &workspace.connection,
        &change,
        &basis,
        choices,
    )?),
    [RequiresId] UndoTicketTagMove {
        move_request_id: String,
    } => {
        crate::ticket_tag_moves::undo(&workspace.connection, &move_request_id)?;
        WriteResult::Deleted
    },
    Batch {
        operations: Vec<BatchOperation>,
    } => {
        WriteResult::Tickets(workspace.apply_batch(operations)?)
    },
    /// Move tickets from the expected Plan assignment, including no Plan.
    MovePlanTickets {
        references: Vec<String>,
        from_plan_id: Option<String>,
        to_plan_id: Option<String>,
        /// Undo skips tickets whose current placement cannot be reversed safely.
        skip_conflicts: bool,
    } => WriteResult::PlanTicketMove(crate::ticket_change::move_plan_tickets(
        &workspace.connection,
        references,
        from_plan_id.as_deref(),
        to_plan_id.as_deref(),
        skip_conflicts,
    )?),
    SetTrashed {
        reference: String,
        trashed: bool,
        agent: Option<String>,
    } => WriteResult::Ticket(workspace.set_trashed(&reference, trashed, agent.as_deref())?),
    AddActivity {
        reference: String,
        brief: String,
        agent: Option<String>,
    } => WriteResult::Activity(workspace.add_activity(&reference, &brief, agent.as_deref())?),
    AddActivityWithDetails {
        reference: String,
        brief: String,
        agent: Option<String>,
        details: Option<String>,
        existing_document_id: Option<String>,
    } => WriteResult::Activity(workspace.add_activity_with_details(
        &reference,
        &brief,
        agent.as_deref(),
        details.as_deref(),
        existing_document_id.as_deref(),
    )?),
    EditActivity {
        reference: String,
        id: String,
        patch: ActivityPatch,
    } => WriteResult::Activity(workspace.edit_activity(&reference, &id, patch)?),
    DeleteActivity {
        reference: String,
        id: String,
    } => {
        workspace.delete_activity(&reference, &id)?;
        WriteResult::Deleted
    },
    AddTag {
        reference: String,
        name: String,
        // Omitted when absent so the canonical form of a request without an agent, which
        // a stored outcome is compared against on replay, is unchanged.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<String>,
    } => WriteResult::Ticket(workspace.add_tag_as(&reference, &name, agent.as_deref())?),
    RemoveTag {
        reference: String,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<String>,
    } => WriteResult::Ticket(workspace.remove_tag_as(&reference, &name, agent.as_deref())?),
    MarkDuplicate {
        source: String,
        canonical: String,
        agent: Option<String>,
    } => WriteResult::Ticket(workspace.mark_duplicate(&source, &canonical, agent.as_deref())?),
    MarkDuplicateReviewed {
        source: String,
        canonical: String,
        expected_canonical: String,
        decisions: Vec<crate::DependencyDecision>,
        agent: Option<String>,
    } => WriteResult::Ticket(workspace.mark_duplicate_reviewed(
        &source,
        &canonical,
        &expected_canonical,
        decisions,
        agent.as_deref(),
    )?),
    EditDependenciesReviewed {
        source: String,
        canonical: String,
        expected_canonical: String,
        decisions: Vec<crate::DependencyDecision>,
        agent: Option<String>,
    } => WriteResult::Ticket(workspace.edit_dependencies_reviewed(
        &source,
        &canonical,
        &expected_canonical,
        decisions,
        agent.as_deref(),
    )?),
    RemoveDuplicate {
        source: String,
        agent: Option<String>,
    } => {
        WriteResult::Ticket(workspace.remove_duplicate(&source, agent.as_deref())?)
    },
    TakeOwnership {
        reference: String,
        agent: Option<String>,
    } => {
        WriteResult::Ticket(workspace.take_ownership(&reference, agent.as_deref())?)
    },
    AddContextualRelationship {
        source: String,
        target: String,
        kind: RelationshipKind,
        agent: Option<String>,
    } => WriteResult::Ticket(workspace.add_contextual_relationship(
        &source,
        &target,
        kind,
        agent.as_deref(),
    )?),
    RemoveContextualRelationship {
        source: String,
        target: String,
        kind: RelationshipKind,
        agent: Option<String>,
    } => WriteResult::Ticket(workspace.remove_contextual_relationship(
        &source,
        &target,
        kind,
        agent.as_deref(),
    )?),
    AddDependency {
        blocker: String,
        dependent: String,
        agent: Option<String>,
    } => {
        WriteResult::Ticket(workspace.add_dependency(&blocker, &dependent, agent.as_deref())?)
    },
    RemoveDependency {
        blocker: String,
        dependent: String,
        agent: Option<String>,
    } => WriteResult::Ticket(workspace.remove_dependency(
        &blocker,
        &dependent,
        agent.as_deref(),
    )?),
    SetParent {
        child: String,
        parent: Option<String>,
        agent: Option<String>,
    } => {
        WriteResult::Ticket(workspace.set_parent(&child, parent.as_deref(), agent.as_deref())?)
    },
    DetachChild {
        parent: String,
        child: String,
        agent: Option<String>,
    } => WriteResult::Ticket(workspace.detach_child(&parent, &child, agent.as_deref())?),
    CreateProject {
        name: String,
        path: String,
    } => {
        WriteResult::Project(workspace.create_project(&name, &path)?)
    },
    EditProject {
        id: String,
        name: String,
        path: String,
    } => {
        WriteResult::Project(workspace.edit_project(&id, &name, &path)?)
    },
    RegisterCheckout {
        id: String,
        path: String,
    } => {
        WriteResult::Project(workspace.register_checkout(&id, &path)?)
    },
    RemoveCheckout {
        id: String,
        path: String,
    } => {
        WriteResult::Project(workspace.remove_checkout(&id, &path)?)
    },
    CreatePlan {
        name: String,
    } => WriteResult::Plan(workspace.create_plan(&name)?),
    ChangePlan {
        id: String,
        name: Option<String>,
        archived: Option<bool>,
    } => {
        WriteResult::Plan(workspace.change_plan(&id, name.as_deref(), archived)?)
    },
    SetPlanDocument {
        plan_id: String,
        document_id: String,
        present: bool,
    } => WriteResult::Plan(workspace.set_plan_document(&plan_id, &document_id, present)?),
    SetPlanSpec {
        plan_id: String,
        document_id: Option<String>,
    } => WriteResult::Plan(workspace.set_plan_spec(&plan_id, document_id.as_deref())?),
    SetPlanPurpose {
        id: String,
        purpose: String,
    } => {
        WriteResult::Plan(workspace.set_plan_purpose(&id, &purpose)?)
    },
    SetPlan {
        reference: String,
        plan: Option<String>,
        agent: Option<String>,
    } => {
        WriteResult::Ticket(workspace.set_plan(&reference, plan.as_deref(), agent.as_deref())?)
    },
    /// Make an earlier version of a ticket or Document current again.
    RestoreVersion {
        id: i64,
    } => {
        workspace.restore_version(id)?;
        WriteResult::Deleted
    },
    /// Settle fields of a record that needs review after sync.
    ResolveSyncConflict {
        kind: crate::SyncKind,
        id: String,
        resolutions: Vec<crate::sync::SyncResolution>,
    } => {
        workspace.resolve_sync_conflict(kind, &id, &resolutions)?;
        WriteResult::Deleted
    },
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
// Results are owned at the public boundary; boxing tickets would complicate every caller.
#[allow(clippy::large_enum_variant)]
pub enum WriteResult {
    Today(crate::today::TodayChange),
    TodayReminder(Option<crate::today::TodayChange>),
    TodayBatch(Vec<crate::today::TodayChange>),
    RemoteAttachmentRemoved(crate::RemoteAttachmentRemoval),
    Attachment(crate::Attachment),
    Document(Document),
    Note(crate::Note),
    NoteWithdrawn(bool),
    NoteLinked(bool),
    Notes(Vec<crate::Note>),
    Board(crate::Board),
    BoardRenamed,
    NotesTrashed(bool),
    BoardTrashed(bool),
    Group(crate::Group),
    BoardBatch(Vec<crate::BoardOperationResult>),
    GroupRenamed,
    NotesConnected(bool),
    NotesMoved(crate::NoteMove),
    NoteMoveSet(bool),
    WorkflowGuideChosen(Option<String>),
    ProjectWorkflowGuideChosen(ProjectWorkflowGuideChoice),
    WorkflowGuideStopped,
    WorkflowGuideTrashed {
        was_active: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        project_ids: Vec<String>,
    },
    Ticket(Ticket),
    Tickets(Vec<Ticket>),
    SetupAnswer(crate::SetupAnswer),
    SetupUndone(crate::SetupUndone),
    ChangedTickets(crate::ChangedTickets),
    UndoneTickets(crate::UndoneTickets),
    PlanTicketMove(PlanTicketMove),
    SendBack(crate::SendBackOutcome),
    WorkflowDecision(crate::WorkflowDecision),
    TicketTag(crate::TicketTag),
    TicketTagMove(crate::AppliedTicketTagMove),
    Activity(Activity),
    Proposal(crate::Proposal),
    Discussion(crate::Discussion),
    DiscussionEntry(crate::DiscussionEntry),
    PlanUpdate(crate::PlanUpdate),
    Evidence(Evidence),
    Project(Project),
    Plan(Plan),
    /// A reminder now: the due time as stored, or none after a dismissal.
    Reminder(Option<String>),
    /// Whether the ticket is now followed.
    Following(bool),
    /// The read state the given inbox entries now have.
    InboxRead(bool),
    Deleted,
}

/// Request IDs still replay the original snapshot, including the state seen at
/// that write. Convert just the serialized state of affected Ticket results.
pub(crate) fn migrate_source_state_outcomes(
    connection: &rusqlite::Connection,
) -> Result<(), Error> {
    use serde_json::Value;

    fn migrate_ticket(ticket: &mut Value) -> Result<(), Error> {
        if let Some(source) = ticket.get_mut("source")
            && let Some(state) = source["state"]["state"].as_str()
        {
            let observed = crate::source::legacy_state(
                source["provider"].as_str().unwrap_or_default(),
                state,
                source["state"]["reason"].as_str(),
            );
            source["state"] = serde_json::to_value(observed)?;
        }
        Ok(())
    }

    let ids: Vec<String> = connection
        .prepare(
            "SELECT id FROM request_outcomes WHERE CASE WHEN json_valid(outcome) THEN
                 CASE json_extract(outcome, '$.kind')
                     WHEN 'ticket' THEN json_type(outcome, '$.value.source.state.state') = 'text'
                     WHEN 'tickets' THEN EXISTS (
                         SELECT 1 FROM json_each(outcome, '$.value')
                         WHERE CASE WHEN type = 'object' THEN json_type(value, '$.source.state.state') = 'text' ELSE 0 END
                     )
                     ELSE 0
                 END ELSE 0 END",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let mut read = connection.prepare("SELECT outcome FROM request_outcomes WHERE id = ?1")?;
    let mut write = connection.prepare("UPDATE request_outcomes SET outcome = ?2 WHERE id = ?1")?;
    for id in ids {
        let saved: String = read.query_row([&id], |row| row.get(0))?;
        let mut outcome: Value = serde_json::from_str(&saved)?;
        match outcome.get_mut("value") {
            Some(Value::Array(tickets)) => {
                for ticket in tickets {
                    migrate_ticket(ticket)?;
                }
            }
            Some(ticket) => migrate_ticket(ticket)?,
            None => {}
        }
        write.execute(rusqlite::params![id, serde_json::to_string(&outcome)?])?;
    }
    Ok(())
}

impl Workspace {
    fn undo_evidence_removal(&self, request_id: &str) -> Result<(), Error> {
        let receipt = write_scope::request_outcome(&self.connection, request_id)?;
        let Some((request, outcome)) = receipt else {
            return Err(Error::EvidenceNotFound(request_id.into()));
        };
        let WriteResult::Evidence(item) = serde_json::from_str(&outcome)? else {
            return Err(Error::EvidenceNotFound(request_id.into()));
        };
        crate::write_scope::run(&self.connection, |tx| {
            match serde_json::from_str(&request)? {
                WriteRequest::DeleteEvidence {
                    reference,
                    retain_for_undo: true,
                    ..
                } => {
                    let ticket = tx.editable(&reference)?;
                    if crate::evidence::Owner::Ticket(&ticket).restore(tx, &item)? {
                        crate::history::record(tx, &ticket, "evidence", "", &item.name, None)?;
                    }
                }
                WriteRequest::DeletePlanEvidence {
                    plan_id,
                    retain_for_undo: true,
                    ..
                } => {
                    crate::plans::get(tx, &plan_id)?;
                    if crate::evidence::Owner::Plan(&plan_id).restore(tx, &item)? {
                        crate::plan_records::record_event(
                            tx,
                            &plan_id,
                            crate::PlanEventChange::PlanEvidenceChanged {
                                evidence_kind: item.kind,
                                name: item.name,
                                added: true,
                            },
                            None,
                        )?;
                    }
                }
                _ => return Err(Error::EvidenceNotFound(request_id.into())),
            }
            Ok(())
        })
    }

    /// Execute a write, optionally retaining its result forever for retry. Different IDs
    /// do not protect against concurrent edits to the same fields.
    pub fn write(
        &mut self,
        request_id: Option<&str>,
        request: WriteRequest,
    ) -> Result<WriteResult, Error> {
        self.write_with_access(request_id, request, true)
    }

    /// Execute a command-line write. Instructions are authored in the desktop;
    /// ordinary Document lifecycle actions are available through both interfaces.
    pub fn write_from_cli(
        &mut self,
        request_id: Option<&str>,
        request: WriteRequest,
    ) -> Result<WriteResult, Error> {
        if matches!(
            request,
            WriteRequest::ChangeSetup { .. } | WriteRequest::UndoSetup { .. }
        ) {
            return Err(Error::TicketType(
                "change the ticket types in the app".into(),
            ));
        }
        if request.preparation() == WritePreparation::DesktopOnly
            || matches!(
                request,
                WriteRequest::ResolveSyncConflict {
                    kind: crate::SyncKind::WorkspaceInstructions,
                    ..
                }
            )
        {
            return Err(Error::InstructionsRequireDesktop);
        }
        // Undo takes a note back without Trash, so no one could restore it.
        if matches!(
            request,
            WriteRequest::SetNoteWithdrawn { .. } | WriteRequest::SetNoteMove { .. }
        ) {
            return Err(Error::UndoRequiresDesktop);
        }
        self.write_with_access(request_id, request, false)
    }

    fn write_with_access(
        &mut self,
        request_id: Option<&str>,
        request: WriteRequest,
        can_edit_instructions: bool,
    ) -> Result<WriteResult, Error> {
        // A blank ID would key unrelated writes to one stored outcome (ADR 0002).
        if request_id.is_some_and(|id| id.trim().is_empty())
            || (request_id.is_none() && request.preparation() == WritePreparation::RequiresId)
        {
            return Err(Error::EmptyRequestId);
        }
        if let WriteRequest::ImportAttachment {
            source,
            display_name,
        } = &request
        {
            let generated = uuid::Uuid::new_v4().to_string();
            return self
                .import_attachment(
                    request_id.unwrap_or(&generated),
                    source,
                    display_name.as_deref(),
                )
                .map(WriteResult::Attachment);
        }
        let generated;
        let request_id = if request_id.is_none() && matches!(request, WriteRequest::Today { .. }) {
            generated = uuid::Uuid::new_v4().to_string();
            Some(generated.as_str())
        } else {
            request_id
        };
        // File coordination must precede BEGIN; nested workflows reuse this scope.
        let _file_moves = if request.preparation() == WritePreparation::AttachmentFileLock {
            Some(self.attachment_backup_lock()?)
        } else {
            self.recover_uploads_for_write()?;
            None
        };
        let canonical = request_id
            .map(|_| serde_json::to_string(&request))
            .transpose()?;
        self.in_immediate_write(|workspace| {
            workspace.check_planning_write(&request)?;
            if let (Some(id), Some(canonical)) = (request_id, canonical.as_deref())
                && let Some(result) =
                    write_scope::replay_outcome(&workspace.connection, id, canonical)?
            {
                return match result {
                    WriteResult::Attachment(file) => {
                        if matches!(request, WriteRequest::RestoreAttachment { .. }) {
                            crate::attachment_cleanup::reconcile_replayed_restore(
                                &workspace.connection,
                                &file.id,
                            )?;
                        }
                        crate::attachments::replay_attachment(&workspace.connection, file)
                            .map(WriteResult::Attachment)
                    }
                    other => Ok(other),
                };
            }
            if let Some(id) = request_id {
                crate::upload_destination::reject_reserved_request(&workspace.connection, id)?;
            }
            if !can_edit_instructions {
                workspace.check_cli_document_edit(&request)?;
            }
            let outcome = workspace.execute_write(request)?;
            if let (Some(id), Some(canonical)) = (request_id, canonical.as_deref()) {
                write_scope::save_outcome(&workspace.connection, id, canonical, &outcome)?;
                if let WriteResult::Today(ref change) = outcome
                    && (change.previous_todo.as_ref() != Some(&change.todo)
                        || change.previous_tick != change.tick)
                {
                    workspace.remember_today_write(id)?;
                }
            }
            Ok(outcome)
        })
    }
    fn check_cli_document_edit(&self, request: &WriteRequest) -> Result<(), Error> {
        let document_id = match request {
            WriteRequest::ChangeDocument { id, .. } => Some(id.clone()),
            WriteRequest::RestoreVersion { id } => {
                let version = self.version(*id)?;
                (version.kind == crate::RecordKind::Document).then_some(version.record_id)
            }
            WriteRequest::ResolveSyncConflict {
                kind,
                id,
                resolutions,
            } => (*kind == crate::SyncKind::Document
                && resolutions.iter().any(|entry| {
                    matches!(entry.choice, crate::sync::SyncChoice::Edited(_))
                        && matches!(entry.field.as_str(), "title" | "body" | "summary")
                }))
            .then(|| id.clone()),
            _ => None,
        };
        if let Some(id) = document_id
            && self.show_document(&id)?.role.is_some()
        {
            return Err(Error::InstructionsRequireDesktop);
        }
        Ok(())
    }
}
