use crate::{
    Activity, ActivityPatch, BatchOperation, Document, DocumentPatch, Error, Evidence,
    EvidenceInput, InstructionMode, InstructionTopic, Plan, PlanTicketMove, Project,
    ProjectWorkflowGuideChoice, RelationshipKind, Status, Ticket, TicketChange, TicketPatch,
    Workspace,
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

/// A request ID covers the entire operation, including attribution, order and all supplied
/// strings. JSON serialization of this typed request defines equality: array order and exact
/// strings matter; omitted optional fields deserialize to their defaults. IDs share one
/// workspace-wide namespace across all operations.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum WriteRequest {
    RemoveRemoteAttachment {
        id: String,
    },
    QuarantineAttachment {
        id: String,
    },
    RestoreAttachment {
        id: String,
    },
    RenameAttachment {
        id: String,
        display_name: String,
    },
    ImportAttachment {
        source: String,
        display_name: Option<String>,
    },
    SetTicketAttachment {
        reference: String,
        attachment_id: String,
        present: bool,
    },
    ReplaceTicketAttachment {
        reference: String,
        previous_id: String,
        replacement_id: String,
    },
    CreateTicketFromDocument {
        id: String,
        title: String,
        /// Make the local person follow the new ticket, as the desktop preference asks.
        #[serde(default)]
        follow: bool,
    },
    CreateDocument {
        title: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        summary: Option<String>,
        body: String,
    },
    CreateWorkflowGuide,
    CreateTopicInstructions {
        topic: InstructionTopic,
    },
    CreateProjectTopicInstructions {
        project_id: String,
        topic: InstructionTopic,
        #[serde(default)]
        body: String,
        #[serde(default)]
        mode: InstructionMode,
    },
    SetProjectTopicMode {
        project_id: String,
        topic: InstructionTopic,
        mode: InstructionMode,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_document_id: Option<String>,
    },
    ChooseWorkflowGuide {
        id: Option<String>,
    },
    ChooseProjectWorkflowGuide {
        project_id: String,
        choice: ProjectWorkflowGuideChoice,
    },
    StopWorkflowGuide {
        id: String,
    },
    DuplicateWorkflowGuide {
        id: String,
    },
    TrashWorkflowGuide {
        id: String,
    },
    UndoTrashWorkflowGuide {
        id: String,
        was_active: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        project_ids: Vec<String>,
    },
    ChangeDocument {
        id: String,
        patch: DocumentPatch,
    },
    SetDocumentPin {
        id: String,
        pinned: bool,
    },
    SetDocumentTag {
        id: String,
        tag: String,
        present: bool,
    },
    KeepDocument {
        id: String,
    },
    SetTicketDocument {
        reference: String,
        document_id: String,
        present: bool,
    },
    TrashDocument {
        id: String,
    },
    RestoreDocument {
        id: String,
    },
    AddPlanUpdate {
        plan_id: String,
        brief: String,
        agent: Option<String>,
        details: Option<String>,
        existing_document_id: Option<String>,
    },
    EditPlanUpdate {
        plan_id: String,
        id: String,
        patch: ActivityPatch,
    },
    DeletePlanUpdate {
        plan_id: String,
        id: String,
    },
    AddPlanEvidence {
        plan_id: String,
        input: EvidenceInput,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        force_new: bool,
    },
    EditPlanEvidence {
        plan_id: String,
        id: String,
        input: EvidenceInput,
    },
    DeletePlanEvidence {
        plan_id: String,
        id: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        retain_for_undo: bool,
    },
    SetPlanAttachment {
        plan_id: String,
        attachment_id: String,
        present: bool,
    },
    AddEvidence {
        reference: String,
        input: EvidenceInput,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        force_new: bool,
    },
    EditEvidence {
        reference: String,
        id: String,
        input: EvidenceInput,
    },
    DeleteEvidence {
        reference: String,
        id: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        retain_for_undo: bool,
    },
    UndoEvidenceRemoval {
        deletion_request_id: String,
    },
    SetReminder {
        reference: String,
        due_at: Option<String>,
    },
    SetFollowing {
        reference: String,
        following: bool,
    },
    SetInboxRead {
        ids: Vec<i64>,
        read: bool,
    },
    CreateTicket {
        title: String,
        project_id: Option<String>,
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
    },
    ChangeTicket {
        reference: String,
        patch: TicketPatch,
    },
    TicketChange {
        reference: String,
        change: TicketChange,
    },
    SendBack {
        reference: String,
        brief: String,
        expected_status_history_number: i64,
    },
    UndoSendBack {
        reference: String,
        send_request_id: String,
    },
    AddTicketTagToGroup {
        group_id: String,
        name: String,
    },
    ApplyTicketTagMove {
        change: crate::TicketTagMove,
        basis: String,
        choices: Vec<crate::TicketTagMoveChoice>,
    },
    UndoTicketTagMove {
        move_request_id: String,
    },
    Batch {
        operations: Vec<BatchOperation>,
    },
    /// Move tickets from the expected Plan assignment, including no Plan.
    MovePlanTickets {
        references: Vec<String>,
        from_plan_id: Option<String>,
        to_plan_id: Option<String>,
        /// Undo skips tickets whose current placement cannot be reversed safely.
        skip_conflicts: bool,
    },
    SetTrashed {
        reference: String,
        trashed: bool,
        agent: Option<String>,
    },
    AddActivity {
        reference: String,
        brief: String,
        agent: Option<String>,
    },
    AddActivityWithDetails {
        reference: String,
        brief: String,
        agent: Option<String>,
        details: Option<String>,
        existing_document_id: Option<String>,
    },
    EditActivity {
        reference: String,
        id: String,
        patch: ActivityPatch,
    },
    DeleteActivity {
        reference: String,
        id: String,
    },
    AddTag {
        reference: String,
        name: String,
        // Omitted when absent so the canonical form of a request without an agent, which
        // a stored outcome is compared against on replay, is unchanged.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<String>,
    },
    RemoveTag {
        reference: String,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<String>,
    },
    MarkDuplicate {
        source: String,
        canonical: String,
        agent: Option<String>,
    },
    MarkDuplicateReviewed {
        source: String,
        canonical: String,
        expected_canonical: String,
        decisions: Vec<crate::DependencyDecision>,
        agent: Option<String>,
    },
    EditDependenciesReviewed {
        source: String,
        canonical: String,
        expected_canonical: String,
        decisions: Vec<crate::DependencyDecision>,
        agent: Option<String>,
    },
    RemoveDuplicate {
        source: String,
        agent: Option<String>,
    },
    TakeOwnership {
        reference: String,
        agent: Option<String>,
    },
    AddContextualRelationship {
        source: String,
        target: String,
        kind: RelationshipKind,
        agent: Option<String>,
    },
    RemoveContextualRelationship {
        source: String,
        target: String,
        kind: RelationshipKind,
        agent: Option<String>,
    },
    AddDependency {
        blocker: String,
        dependent: String,
        agent: Option<String>,
    },
    RemoveDependency {
        blocker: String,
        dependent: String,
        agent: Option<String>,
    },
    SetParent {
        child: String,
        parent: Option<String>,
        agent: Option<String>,
    },
    DetachChild {
        parent: String,
        child: String,
        agent: Option<String>,
    },
    CreateProject {
        name: String,
        path: String,
    },
    EditProject {
        id: String,
        name: String,
        path: String,
    },
    RegisterCheckout {
        id: String,
        path: String,
    },
    RemoveCheckout {
        id: String,
        path: String,
    },
    CreatePlan {
        name: String,
    },
    ChangePlan {
        id: String,
        name: Option<String>,
        archived: Option<bool>,
    },
    SetPlanDocument {
        plan_id: String,
        document_id: String,
        present: bool,
    },
    SetPlanSpec {
        plan_id: String,
        document_id: Option<String>,
    },
    SetPlanPurpose {
        id: String,
        purpose: String,
    },
    SetPlan {
        reference: String,
        plan: Option<String>,
        agent: Option<String>,
    },
    /// Make an earlier version of a ticket or Document current again.
    RestoreVersion {
        id: i64,
    },
    /// Settle fields of a record that needs review after sync.
    ResolveSyncConflict {
        kind: crate::SyncKind,
        id: String,
        resolutions: Vec<crate::sync::SyncResolution>,
    },
}
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
// Results are owned at the public boundary; boxing tickets would complicate every caller.
#[allow(clippy::large_enum_variant)]
pub enum WriteResult {
    RemoteAttachmentRemoved(crate::RemoteAttachmentRemoval),
    Attachment(crate::Attachment),
    Document(Document),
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
    PlanTicketMove(PlanTicketMove),
    SendBack(crate::SendBackOutcome),
    TicketTag(crate::TicketTag),
    TicketTagMove(crate::AppliedTicketTagMove),
    Activity(Activity),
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
        let receipt: Option<(String, String)> = self
            .connection
            .query_row(
                "SELECT request, outcome FROM request_outcomes WHERE id = ?1",
                [request_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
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
            WriteRequest::CreateWorkflowGuide
                | WriteRequest::CreateTopicInstructions { .. }
                | WriteRequest::CreateProjectTopicInstructions { .. }
                | WriteRequest::SetProjectTopicMode { .. }
                | WriteRequest::ChooseWorkflowGuide { .. }
                | WriteRequest::ChooseProjectWorkflowGuide { .. }
                | WriteRequest::StopWorkflowGuide { .. }
                | WriteRequest::DuplicateWorkflowGuide { .. }
                | WriteRequest::TrashWorkflowGuide { .. }
                | WriteRequest::UndoTrashWorkflowGuide { .. }
                | WriteRequest::ResolveSyncConflict {
                    kind: crate::SyncKind::WorkspaceInstructions,
                    ..
                }
        ) {
            return Err(Error::InstructionsRequireDesktop);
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
            || (request_id.is_none()
                && matches!(
                    request,
                    WriteRequest::SendBack { .. }
                        | WriteRequest::UndoSendBack { .. }
                        | WriteRequest::ApplyTicketTagMove { .. }
                        | WriteRequest::UndoTicketTagMove { .. }
                ))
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
        self.recover_uploads()?;
        // File coordination must precede BEGIN; nested workflows reuse this scope.
        let _file_moves = if matches!(
            request,
            WriteRequest::QuarantineAttachment { .. } | WriteRequest::RestoreAttachment { .. }
        ) {
            Some(self.attachment_backup_lock()?)
        } else {
            None
        };
        let canonical = serde_json::to_string(&request)?;
        self.connection.execute_batch("BEGIN IMMEDIATE")?;
        let tx_guard = crate::write_scope::begin_outer_transaction(&self.connection);
        let result = (|| {
            if let Some(id) = request_id {
                let stored: Option<(String, String)> = self
                    .connection
                    .query_row(
                        "SELECT request, outcome FROM request_outcomes WHERE id = ?1",
                        [id],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()?;
                if let Some((previous, outcome)) = stored {
                    if previous != canonical {
                        return Err(Error::RequestConflict(id.to_owned()));
                    }
                    let result = serde_json::from_str(&outcome)?;
                    return match result {
                        WriteResult::Attachment(file) => {
                            if matches!(request, WriteRequest::RestoreAttachment { .. })
                                && let Ok(current) =
                                    crate::attachments::read_attachment(&self.connection, &file.id)
                                && current.purge_state == crate::AttachmentPurgeState::Retained
                                && !current.quarantined
                            {
                                crate::attachment_cleanup::restore_reference(
                                    &self.connection,
                                    &file.id,
                                )?;
                            }
                            crate::attachments::replay_attachment(&self.connection, file)
                                .map(WriteResult::Attachment)
                        }
                        other => Ok(other),
                    };
                }
            }
            if let Some(id) = request_id {
                let reserved: bool = self.connection.query_row("SELECT EXISTS(SELECT 1 FROM attachment_upload_destinations WHERE request_id=?1)", [id], |r| r.get(0))?;
                if reserved {
                    return Err(Error::RequestConflict(id.into()));
                }
            }
            if !can_edit_instructions {
                self.check_cli_document_edit(&request)?;
            }
            let outcome = self.execute_write(request)?;
            if let Some(id) = request_id {
                self.connection.execute(
                    "INSERT INTO request_outcomes (id, request, outcome) VALUES (?1, ?2, ?3)",
                    params![id, canonical, serde_json::to_string(&outcome)?],
                )?;
            }
            Ok(outcome)
        })();
        match result {
            Ok(outcome) => {
                if let Err(error) = self.connection.execute_batch("COMMIT") {
                    let _ = self.connection.execute_batch("ROLLBACK");
                    tx_guard.finish_rollback();
                    return Err(error.into());
                }
                tx_guard.finish_commit(&self.connection)?;
                Ok(outcome)
            }
            Err(error) => {
                let _ = self.connection.execute_batch("ROLLBACK");
                tx_guard.finish_rollback();
                Err(error)
            }
        }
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
            WriteRequest::RemoveRemoteAttachment { .. }
            | WriteRequest::QuarantineAttachment { .. }
            | WriteRequest::RestoreAttachment { .. }
            | WriteRequest::RenameAttachment { .. }
            | WriteRequest::ImportAttachment { .. }
            | WriteRequest::SetTicketAttachment { .. }
            | WriteRequest::ReplaceTicketAttachment { .. }
            | WriteRequest::CreateTicketFromDocument { .. }
            | WriteRequest::CreateDocument { .. }
            | WriteRequest::CreateWorkflowGuide
            | WriteRequest::CreateTopicInstructions { .. }
            | WriteRequest::CreateProjectTopicInstructions { .. }
            | WriteRequest::SetProjectTopicMode { .. }
            | WriteRequest::ChooseWorkflowGuide { .. }
            | WriteRequest::ChooseProjectWorkflowGuide { .. }
            | WriteRequest::StopWorkflowGuide { .. }
            | WriteRequest::DuplicateWorkflowGuide { .. }
            | WriteRequest::TrashWorkflowGuide { .. }
            | WriteRequest::UndoTrashWorkflowGuide { .. }
            | WriteRequest::SetDocumentPin { .. }
            | WriteRequest::SetDocumentTag { .. }
            | WriteRequest::KeepDocument { .. }
            | WriteRequest::SetTicketDocument { .. }
            | WriteRequest::TrashDocument { .. }
            | WriteRequest::RestoreDocument { .. }
            | WriteRequest::AddPlanUpdate { .. }
            | WriteRequest::EditPlanUpdate { .. }
            | WriteRequest::DeletePlanUpdate { .. }
            | WriteRequest::AddPlanEvidence { .. }
            | WriteRequest::EditPlanEvidence { .. }
            | WriteRequest::DeletePlanEvidence { .. }
            | WriteRequest::SetPlanAttachment { .. }
            | WriteRequest::AddEvidence { .. }
            | WriteRequest::EditEvidence { .. }
            | WriteRequest::DeleteEvidence { .. }
            | WriteRequest::UndoEvidenceRemoval { .. }
            | WriteRequest::SetReminder { .. }
            | WriteRequest::SetFollowing { .. }
            | WriteRequest::SetInboxRead { .. }
            | WriteRequest::CreateTicket { .. }
            | WriteRequest::CreateTicketWithContent { .. }
            | WriteRequest::ChangeTicket { .. }
            | WriteRequest::TicketChange { .. }
            | WriteRequest::SendBack { .. }
            | WriteRequest::UndoSendBack { .. }
            | WriteRequest::Batch { .. }
            | WriteRequest::SetTrashed { .. }
            | WriteRequest::AddActivity { .. }
            | WriteRequest::AddActivityWithDetails { .. }
            | WriteRequest::EditActivity { .. }
            | WriteRequest::DeleteActivity { .. }
            | WriteRequest::AddTag { .. }
            | WriteRequest::RemoveTag { .. }
            | WriteRequest::AddTicketTagToGroup { .. }
            | WriteRequest::ApplyTicketTagMove { .. }
            | WriteRequest::UndoTicketTagMove { .. }
            | WriteRequest::MarkDuplicate { .. }
            | WriteRequest::MarkDuplicateReviewed { .. }
            | WriteRequest::EditDependenciesReviewed { .. }
            | WriteRequest::RemoveDuplicate { .. }
            | WriteRequest::TakeOwnership { .. }
            | WriteRequest::AddContextualRelationship { .. }
            | WriteRequest::RemoveContextualRelationship { .. }
            | WriteRequest::AddDependency { .. }
            | WriteRequest::RemoveDependency { .. }
            | WriteRequest::SetParent { .. }
            | WriteRequest::DetachChild { .. }
            | WriteRequest::CreateProject { .. }
            | WriteRequest::EditProject { .. }
            | WriteRequest::RegisterCheckout { .. }
            | WriteRequest::RemoveCheckout { .. }
            | WriteRequest::CreatePlan { .. }
            | WriteRequest::ChangePlan { .. }
            | WriteRequest::MovePlanTickets { .. }
            | WriteRequest::SetPlanDocument { .. }
            | WriteRequest::SetPlanSpec { .. }
            | WriteRequest::SetPlanPurpose { .. }
            | WriteRequest::SetPlan { .. } => None,
        };
        if let Some(id) = document_id
            && self.show_document(&id)?.role.is_some()
        {
            return Err(Error::InstructionsRequireDesktop);
        }
        Ok(())
    }

    fn execute_write(&mut self, request: WriteRequest) -> Result<WriteResult, Error> {
        Ok(match request {
            WriteRequest::RemoveRemoteAttachment { id } => {
                WriteResult::RemoteAttachmentRemoved(self.remove_remote_attachment(&id)?)
            }
            WriteRequest::QuarantineAttachment { id } => {
                WriteResult::Attachment(self.quarantine_attachment_locked(&id)?)
            }
            WriteRequest::RestoreAttachment { id } => {
                WriteResult::Attachment(self.restore_attachment_locked(&id)?)
            }
            WriteRequest::RenameAttachment { id, display_name } => {
                WriteResult::Attachment(self.rename_attachment(&id, &display_name)?)
            }
            WriteRequest::ImportAttachment { .. } => {
                return Err(Error::Attachment(
                    "uploads must run outside a database transaction".into(),
                ));
            }
            WriteRequest::SetTicketAttachment {
                reference,
                attachment_id,
                present,
            } => WriteResult::Ticket(self.set_ticket_attachment(
                &reference,
                &attachment_id,
                present,
            )?),
            WriteRequest::ReplaceTicketAttachment {
                reference,
                previous_id,
                replacement_id,
            } => WriteResult::Ticket(self.replace_ticket_attachment(
                &reference,
                &previous_id,
                &replacement_id,
            )?),
            WriteRequest::CreateTicketFromDocument { id, title, follow } => WriteResult::Ticket(
                self.create_ticket_from_document_following(&id, &title, follow)?,
            ),
            WriteRequest::CreateDocument {
                title,
                summary,
                body,
            } => WriteResult::Document(self.create_document_with_summary(
                title.as_deref(),
                summary.as_deref(),
                &body,
            )?),
            WriteRequest::CreateWorkflowGuide => {
                WriteResult::Document(self.create_workflow_guide()?)
            }
            WriteRequest::CreateTopicInstructions { topic } => {
                WriteResult::Document(self.create_topic_instructions(topic)?)
            }
            WriteRequest::CreateProjectTopicInstructions {
                project_id,
                topic,
                body,
                mode,
            } => WriteResult::Document(self.create_project_topic_instructions(
                &project_id,
                topic,
                &body,
                mode,
            )?),
            WriteRequest::SetProjectTopicMode {
                project_id,
                topic,
                mode,
                expected_document_id,
            } => WriteResult::Document(self.set_project_topic_mode_on(
                &project_id,
                topic,
                mode,
                expected_document_id.as_deref(),
            )?),
            WriteRequest::ChooseWorkflowGuide { id } => {
                self.choose_workflow_guide(id.as_deref())?;
                WriteResult::WorkflowGuideChosen(id)
            }
            WriteRequest::ChooseProjectWorkflowGuide { project_id, choice } => {
                self.choose_project_workflow_guide(&project_id, &choice)?;
                WriteResult::ProjectWorkflowGuideChosen(choice)
            }
            WriteRequest::StopWorkflowGuide { id } => {
                self.stop_workflow_guide(&id)?;
                WriteResult::WorkflowGuideStopped
            }
            WriteRequest::DuplicateWorkflowGuide { id } => {
                WriteResult::Document(self.duplicate_workflow_guide(&id)?)
            }
            WriteRequest::TrashWorkflowGuide { id } => {
                let (was_active, project_ids) = self.trash_workflow_guide(&id)?;
                WriteResult::WorkflowGuideTrashed {
                    was_active,
                    project_ids,
                }
            }
            WriteRequest::UndoTrashWorkflowGuide {
                id,
                was_active,
                project_ids,
            } => WriteResult::Document(self.undo_trash_workflow_guide(
                &id,
                was_active,
                &project_ids,
            )?),
            WriteRequest::ChangeDocument { id, patch } => {
                WriteResult::Document(self.change_document(&id, patch)?)
            }
            WriteRequest::SetDocumentPin { id, pinned } => {
                self.set_document_pin(&id, pinned)?;
                WriteResult::Deleted
            }
            WriteRequest::SetDocumentTag { id, tag, present } => {
                self.set_document_tag(&id, &tag, present)?;
                WriteResult::Deleted
            }
            WriteRequest::SetTicketDocument {
                reference,
                document_id,
                present,
            } => {
                WriteResult::Ticket(self.set_ticket_document(&reference, &document_id, present)?)
            }
            WriteRequest::KeepDocument { id } => WriteResult::Document(self.keep_document(&id)?),
            WriteRequest::TrashDocument { id } => {
                WriteResult::Document(self.set_document_trashed(&id, true)?)
            }
            WriteRequest::RestoreDocument { id } => {
                WriteResult::Document(self.set_document_trashed(&id, false)?)
            }
            WriteRequest::AddPlanUpdate {
                plan_id,
                brief,
                agent,
                details,
                existing_document_id,
            } => WriteResult::PlanUpdate(self.add_plan_update(
                &plan_id,
                &brief,
                agent.as_deref(),
                details.as_deref(),
                existing_document_id.as_deref(),
            )?),
            WriteRequest::EditPlanUpdate { plan_id, id, patch } => {
                WriteResult::PlanUpdate(self.edit_plan_update(&plan_id, &id, patch)?)
            }
            WriteRequest::DeletePlanUpdate { plan_id, id } => {
                self.delete_plan_update(&plan_id, &id)?;
                WriteResult::Deleted
            }
            WriteRequest::AddPlanEvidence {
                plan_id,
                input,
                force_new,
            } => WriteResult::Evidence(self.record_plan_evidence(&plan_id, input, force_new)?),
            WriteRequest::EditPlanEvidence { plan_id, id, input } => {
                WriteResult::Evidence(self.edit_plan_evidence(&plan_id, &id, input)?)
            }
            WriteRequest::DeletePlanEvidence {
                plan_id,
                id,
                retain_for_undo,
            } => {
                let removed = self.remove_plan_evidence(&plan_id, &id)?;
                if retain_for_undo {
                    WriteResult::Evidence(removed)
                } else {
                    WriteResult::Deleted
                }
            }
            WriteRequest::SetPlanAttachment {
                plan_id,
                attachment_id,
                present,
            } => WriteResult::Plan(self.set_plan_attachment(&plan_id, &attachment_id, present)?),
            WriteRequest::AddEvidence {
                reference,
                input,
                force_new,
            } => WriteResult::Evidence(self.record_evidence(&reference, input, force_new)?),
            WriteRequest::EditEvidence {
                reference,
                id,
                input,
            } => WriteResult::Evidence(self.edit_evidence(&reference, &id, input)?),
            WriteRequest::DeleteEvidence {
                reference,
                id,
                retain_for_undo,
            } => {
                let removed = self.remove_evidence(&reference, &id)?;
                if retain_for_undo {
                    WriteResult::Evidence(removed)
                } else {
                    WriteResult::Deleted
                }
            }
            WriteRequest::UndoEvidenceRemoval {
                deletion_request_id,
            } => {
                self.undo_evidence_removal(&deletion_request_id)?;
                WriteResult::Deleted
            }
            WriteRequest::SetReminder { reference, due_at } => {
                self.set_reminder(&reference, due_at.as_deref())?;
                WriteResult::Reminder(self.reminder(&reference)?)
            }
            WriteRequest::SetFollowing {
                reference,
                following,
            } => {
                self.set_following(&reference, following)?;
                WriteResult::Following(following)
            }
            WriteRequest::SetInboxRead { ids, read } => {
                self.set_inbox_read(&ids, read)?;
                WriteResult::InboxRead(read)
            }
            WriteRequest::CreateTicket { title, project_id } => {
                WriteResult::Ticket(self.create_ticket_in_project(&title, project_id.as_deref())?)
            }
            WriteRequest::CreateTicketWithContent {
                title,
                body,
                status,
                project_id,
                plan_id,
                tags,
                follow,
                blockers,
            } => {
                let mut tickets = self.apply_batch_following(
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
            }
            WriteRequest::ChangeTicket { reference, patch } => {
                WriteResult::Ticket(self.change_ticket(&reference, patch)?)
            }
            WriteRequest::TicketChange { reference, change } => {
                WriteResult::Ticket(self.apply_ticket_change(&reference, change)?)
            }
            WriteRequest::AddTicketTagToGroup { group_id, name } => {
                WriteResult::TicketTag(self.add_ticket_tag_to_group(&group_id, &name)?)
            }
            WriteRequest::ApplyTicketTagMove {
                change,
                basis,
                choices,
            } => WriteResult::TicketTagMove(crate::ticket_tag_moves::apply(
                &self.connection,
                &change,
                &basis,
                choices,
            )?),
            WriteRequest::UndoTicketTagMove { move_request_id } => {
                crate::ticket_tag_moves::undo(&self.connection, &move_request_id)?;
                WriteResult::Deleted
            }
            WriteRequest::SendBack {
                reference,
                brief,
                expected_status_history_number,
            } => WriteResult::SendBack(crate::ticket_change::send_back(
                &self.connection,
                &reference,
                &brief,
                expected_status_history_number,
            )?),
            WriteRequest::UndoSendBack {
                reference,
                send_request_id,
            } => {
                let (sent, _) = crate::ticket_change::saved_send_back(
                    &self.connection,
                    &reference,
                    &send_request_id,
                )?;
                WriteResult::Ticket(crate::ticket_change::undo_send_back(
                    &self.connection,
                    &reference,
                    sent,
                )?)
            }
            WriteRequest::Batch { operations } => {
                WriteResult::Tickets(self.apply_batch(operations)?)
            }
            WriteRequest::MovePlanTickets {
                references,
                from_plan_id,
                to_plan_id,
                skip_conflicts,
            } => WriteResult::PlanTicketMove(crate::ticket_change::move_plan_tickets(
                &self.connection,
                references,
                from_plan_id.as_deref(),
                to_plan_id.as_deref(),
                skip_conflicts,
            )?),
            WriteRequest::SetTrashed {
                reference,
                trashed,
                agent,
            } => WriteResult::Ticket(self.set_trashed(&reference, trashed, agent.as_deref())?),
            WriteRequest::AddActivity {
                reference,
                brief,
                agent,
            } => WriteResult::Activity(self.add_activity(&reference, &brief, agent.as_deref())?),
            WriteRequest::AddActivityWithDetails {
                reference,
                brief,
                agent,
                details,
                existing_document_id,
            } => WriteResult::Activity(self.add_activity_with_details(
                &reference,
                &brief,
                agent.as_deref(),
                details.as_deref(),
                existing_document_id.as_deref(),
            )?),
            WriteRequest::EditActivity {
                reference,
                id,
                patch,
            } => WriteResult::Activity(self.edit_activity(&reference, &id, patch)?),
            WriteRequest::DeleteActivity { reference, id } => {
                self.delete_activity(&reference, &id)?;
                WriteResult::Deleted
            }
            WriteRequest::AddTag {
                reference,
                name,
                agent,
            } => WriteResult::Ticket(self.add_tag_as(&reference, &name, agent.as_deref())?),
            WriteRequest::RemoveTag {
                reference,
                name,
                agent,
            } => WriteResult::Ticket(self.remove_tag_as(&reference, &name, agent.as_deref())?),
            WriteRequest::MarkDuplicate {
                source,
                canonical,
                agent,
            } => WriteResult::Ticket(self.mark_duplicate(&source, &canonical, agent.as_deref())?),
            WriteRequest::MarkDuplicateReviewed {
                source,
                canonical,
                expected_canonical,
                decisions,
                agent,
            } => WriteResult::Ticket(self.mark_duplicate_reviewed(
                &source,
                &canonical,
                &expected_canonical,
                decisions,
                agent.as_deref(),
            )?),
            WriteRequest::EditDependenciesReviewed {
                source,
                canonical,
                expected_canonical,
                decisions,
                agent,
            } => WriteResult::Ticket(self.edit_dependencies_reviewed(
                &source,
                &canonical,
                &expected_canonical,
                decisions,
                agent.as_deref(),
            )?),
            WriteRequest::RemoveDuplicate { source, agent } => {
                WriteResult::Ticket(self.remove_duplicate(&source, agent.as_deref())?)
            }
            WriteRequest::TakeOwnership { reference, agent } => {
                WriteResult::Ticket(self.take_ownership(&reference, agent.as_deref())?)
            }
            WriteRequest::AddContextualRelationship {
                source,
                target,
                kind,
                agent,
            } => WriteResult::Ticket(self.add_contextual_relationship(
                &source,
                &target,
                kind,
                agent.as_deref(),
            )?),
            WriteRequest::RemoveContextualRelationship {
                source,
                target,
                kind,
                agent,
            } => WriteResult::Ticket(self.remove_contextual_relationship(
                &source,
                &target,
                kind,
                agent.as_deref(),
            )?),
            WriteRequest::AddDependency {
                blocker,
                dependent,
                agent,
            } => {
                WriteResult::Ticket(self.add_dependency(&blocker, &dependent, agent.as_deref())?)
            }
            WriteRequest::RemoveDependency {
                blocker,
                dependent,
                agent,
            } => WriteResult::Ticket(self.remove_dependency(
                &blocker,
                &dependent,
                agent.as_deref(),
            )?),
            WriteRequest::SetParent {
                child,
                parent,
                agent,
            } => {
                WriteResult::Ticket(self.set_parent(&child, parent.as_deref(), agent.as_deref())?)
            }
            WriteRequest::DetachChild {
                parent,
                child,
                agent,
            } => WriteResult::Ticket(self.detach_child(&parent, &child, agent.as_deref())?),
            WriteRequest::CreateProject { name, path } => {
                WriteResult::Project(self.create_project(&name, &path)?)
            }
            WriteRequest::EditProject { id, name, path } => {
                WriteResult::Project(self.edit_project(&id, &name, &path)?)
            }
            WriteRequest::RegisterCheckout { id, path } => {
                WriteResult::Project(self.register_checkout(&id, &path)?)
            }
            WriteRequest::RemoveCheckout { id, path } => {
                WriteResult::Project(self.remove_checkout(&id, &path)?)
            }
            WriteRequest::CreatePlan { name } => WriteResult::Plan(self.create_plan(&name)?),
            WriteRequest::ChangePlan { id, name, archived } => {
                WriteResult::Plan(self.change_plan(&id, name.as_deref(), archived)?)
            }
            WriteRequest::SetPlanDocument {
                plan_id,
                document_id,
                present,
            } => WriteResult::Plan(self.set_plan_document(&plan_id, &document_id, present)?),
            WriteRequest::SetPlanSpec {
                plan_id,
                document_id,
            } => WriteResult::Plan(self.set_plan_spec(&plan_id, document_id.as_deref())?),
            WriteRequest::RestoreVersion { id } => {
                self.restore_version(id)?;
                WriteResult::Deleted
            }
            WriteRequest::ResolveSyncConflict {
                kind,
                id,
                resolutions,
            } => {
                self.resolve_sync_conflict(kind, &id, &resolutions)?;
                WriteResult::Deleted
            }
            WriteRequest::SetPlanPurpose { id, purpose } => {
                WriteResult::Plan(self.set_plan_purpose(&id, &purpose)?)
            }
            WriteRequest::SetPlan {
                reference,
                plan,
                agent,
            } => {
                WriteResult::Ticket(self.set_plan(&reference, plan.as_deref(), agent.as_deref())?)
            }
        })
    }
}
