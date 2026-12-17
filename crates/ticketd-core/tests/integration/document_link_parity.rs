#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // Setup failures fail the test.

use std::{thread::sleep, time::Duration};

use ticketd_core::{
    Attachment, AttachmentBrowseRow, AttachmentBrowseType, AttachmentCurrentWork, AttachmentFamily,
    AttachmentHome, AttachmentHomePlan, AttachmentStackPage, AttachmentStackScope,
    AttachmentWorkGroup, ContextLink, CurrentWork, CurrentWorkGroup, CurrentWorkPlan, Document,
    DocumentBacklink, DocumentInstructionProject, DocumentPatch, DocumentPlanContext, DocumentRole,
    DocumentSummary, DocumentTicketContext, InstructionMode, InstructionTopic, LibraryTagFilter,
    Plan, Project, Status, Ticket, TicketPatch, Workspace, WriteRequest, WriteResult,
};

/// Timestamps have millisecond resolution; pausing keeps creation and update order strict.
fn tick() {
    sleep(Duration::from_millis(5));
}

fn create_doc(
    workspace: &mut Workspace,
    title: Option<&str>,
    summary: Option<&str>,
    body: &str,
) -> Document {
    tick();
    workspace
        .create_document_with_summary(title, summary, body)
        .unwrap()
}

fn patch_doc(workspace: &mut Workspace, id: &str, body: &str) -> Document {
    tick();
    workspace
        .change_document(
            id,
            DocumentPatch {
                body: Some(body.to_owned()),
                ..Default::default()
            },
        )
        .unwrap()
}

fn open_doc(workspace: &mut Workspace, id: &str) -> Document {
    tick();
    workspace.open_document(id).unwrap()
}

fn import_file(workspace: &mut Workspace, name: &str, bytes: &[u8]) -> Attachment {
    tick();
    workspace
        .import_attachment_bytes(name, name, bytes, |_, _| true)
        .unwrap()
}

fn set_status(workspace: &mut Workspace, reference: &str, status: Status) -> Ticket {
    workspace
        .change_ticket(
            reference,
            TicketPatch {
                status: Some(status),
                ..Default::default()
            },
        )
        .unwrap()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ExpectedContextLink {
    activity_id: Option<String>,
    source_id: String,
    target_id: String,
    source_kind: String,
    target_kind: String,
    passage: String,
    source_label: String,
    target_label: String,
    source_trashed: bool,
    target_trashed: bool,
    explicit: bool,
    has_origin: bool,
    has_link_origin: bool,
    target_created_at: Option<String>,
}

impl From<&ContextLink> for ExpectedContextLink {
    fn from(link: &ContextLink) -> Self {
        Self {
            activity_id: link.activity_id.clone(),
            source_id: link.source_id.clone(),
            target_id: link.target_id.clone(),
            source_kind: link.source_kind.clone(),
            target_kind: link.target_kind.clone(),
            passage: link.passage.clone(),
            source_label: link.source_label.clone(),
            target_label: link.target_label.clone(),
            source_trashed: link.source_trashed,
            target_trashed: link.target_trashed,
            explicit: link.explicit,
            has_origin: link.origin.is_some(),
            has_link_origin: link.link_origin.is_some(),
            target_created_at: link.target_created_at.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ExpectedBacklink {
    source_reference: String,
    source_title: String,
    passage: String,
    source_trashed: bool,
}

impl From<&DocumentBacklink> for ExpectedBacklink {
    fn from(link: &DocumentBacklink) -> Self {
        Self {
            source_reference: link.source_reference.clone(),
            source_title: link.source_title.clone(),
            passage: link.passage.clone(),
            source_trashed: link.source_trashed,
        }
    }
}

struct ParityFixture {
    _dir: tempfile::TempDir,
    workspace: Workspace,

    // Projects & Plans
    proj_active: Project,
    proj_archived: Project,
    plan_alpha: Plan,
    plan_beta: Plan,
    plan_archived: Plan,

    // Tickets (ordered by creation / number)
    t_plan_alpha: Ticket,
    t_todo: Ticket,
    t_in_progress: Ticket,
    t_in_review: Ticket,
    t_done: Ticket,
    t_canceled: Ticket,
    t_trashed: Ticket,
    t_forward: Ticket,

    // Documents
    doc_plan_alpha_only: Document,
    doc_plan_beta_spec: Document,
    doc_plan_beta_non_spec: Document,
    doc_plan_beta_newer: Document,
    doc_archived_spec_open_ticket: Document,
    doc_archived_only: Document,
    doc_finished_done: Document,
    doc_finished_canceled: Document,
    doc_explicit_open: Document,
    doc_mention_open: Document,
    doc_overlap: Document,
    doc_only_trashed_ticket: Document,
    doc_unlinked_target: Document,
    doc_unlinked_mentioner: Document,
    doc_trashed: Document,
    doc_ws_topic: Document,
    doc_proj_active_instr: Document,
    doc_proj_archived_instr: Document,
    doc_act_unkept: Document,
    doc_act_kept: Document,
    doc_plan_upd_unkept: Document,
    doc_plan_upd_kept: Document,

    // Attachments
    file_plan_spec: Attachment,
    file_open_ticket_archived_plan_doc: Attachment,
    file_open_explicit_doc: Attachment,
    file_open_mention_doc: Attachment,
    file_finished_doc: Attachment,
    file_trashed_doc: Attachment,
}

impl ParityFixture {
    fn seed() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();

        let alpha_path = dir.path().join("alpha-repo");
        let archived_path = dir.path().join("legacy-repo");
        std::fs::create_dir_all(&alpha_path).unwrap();
        std::fs::create_dir_all(&archived_path).unwrap();
        let proj_active = workspace
            .create_project("Alpha Repo", alpha_path.to_str().unwrap())
            .unwrap();
        let proj_archived = workspace
            .create_project("Legacy Repo", archived_path.to_str().unwrap())
            .unwrap();

        let plan_alpha = workspace.create_plan("Alpha Plan").unwrap();
        let plan_beta = workspace.create_plan("Beta Plan").unwrap();
        let plan_archived = workspace.create_plan("Shipped Plan").unwrap();

        // Create Documents in deterministic timestamp order using `tick()`.
        let doc_plan_alpha_only = create_doc(
            &mut workspace,
            Some("Alpha notes"),
            None,
            "Alpha plan notes.",
        );
        let mut doc_plan_beta_spec = create_doc(
            &mut workspace,
            Some("Beta spec"),
            Some("Primary checkout specification"),
            "Checkout specification details.",
        );
        let doc_plan_beta_non_spec = create_doc(
            &mut workspace,
            Some("Beta non-spec"),
            None,
            "Shared across plans.",
        );
        let doc_plan_beta_newer = create_doc(
            &mut workspace,
            Some("Beta addendum"),
            None,
            "Newer addendum for beta.",
        );
        let mut doc_archived_spec_open_ticket = create_doc(
            &mut workspace,
            Some("Legacy spec with open ticket"),
            None,
            "Old plan spec picked up by active work.",
        );
        let doc_archived_only = create_doc(
            &mut workspace,
            Some("Shipped plan doc"),
            None,
            "Belongs only to archived plan and done ticket.",
        );
        let mut doc_finished_done = create_doc(
            &mut workspace,
            Some("Done ticket doc"),
            None,
            "Closed by done ticket.",
        );
        let doc_finished_canceled = create_doc(
            &mut workspace,
            Some("Canceled ticket doc"),
            None,
            "Mentioned only by canceled ticket.",
        );
        let mut doc_explicit_open = create_doc(
            &mut workspace,
            Some("Explicit open doc"),
            None,
            "Attached explicitly to in-progress ticket.",
        );
        let mut doc_mention_open = create_doc(
            &mut workspace,
            Some("Mention open doc"),
            None,
            "Initial placeholder.",
        );
        let doc_overlap = create_doc(
            &mut workspace,
            Some("Overlapping doc"),
            None,
            "Linked by both mention and explicit.",
        );
        let doc_only_trashed_ticket = create_doc(
            &mut workspace,
            Some("Trashed ticket only"),
            None,
            "Only linked to a trashed ticket.",
        );
        let mut doc_unlinked_target = create_doc(
            &mut workspace,
            Some("Unlinked target"),
            None,
            "Initial unlinked target.",
        );
        let mut doc_unlinked_mentioner = create_doc(
            &mut workspace,
            Some("Unlinked doc mentioner"),
            None,
            "Initial mentioner.",
        );
        let mut doc_trashed = create_doc(
            &mut workspace,
            Some("Trashed pinned doc"),
            None,
            "Body with trashed file.",
        );

        tick();
        let WriteResult::Document(doc_ws_topic) = workspace
            .write(
                None,
                WriteRequest::CreateTopicInstructions {
                    topic: InstructionTopic::Documents,
                },
            )
            .unwrap()
        else {
            panic!("expected workspace topic document");
        };
        tick();
        let doc_proj_active_instr = workspace
            .create_project_topic_instructions(
                &proj_active.id,
                InstructionTopic::Tickets,
                "Active project ticket rule.",
                InstructionMode::Append,
            )
            .unwrap();
        tick();
        let doc_proj_archived_instr = workspace
            .create_project_topic_instructions(
                &proj_archived.id,
                InstructionTopic::Plans,
                "Legacy project plan rule.",
                InstructionMode::Append,
            )
            .unwrap();

        // Create Tickets T-KQ1 .. T-KQ7; T-KQ8 will be the forward numeric reference target.
        let mut t_plan_alpha = workspace.create_ticket("Alpha plan ticket").unwrap(); // T-KQ1
        let mut t_todo = workspace.create_ticket("Todo ticket").unwrap(); // T-KQ2
        let t_in_progress = workspace.create_ticket("In progress ticket").unwrap(); // T-KQ3
        let mut t_in_review = workspace.create_ticket("In review ticket").unwrap(); // T-KQ4
        let mut t_done = workspace.create_ticket("Done ticket").unwrap(); // T-KQ5
        let mut t_canceled = workspace.create_ticket("Canceled ticket").unwrap(); // T-KQ6
        let mut t_trashed = workspace.create_ticket("Trashed ticket").unwrap(); // T-KQ7

        let forward_ref = "T-KQ8";

        // Update Document bodies & attachments (separated by `tick()` for strict timestamp ordering).
        let file_trashed_doc = import_file(&mut workspace, "trashed-shot.png", b"trashed");
        let trashed_uri = workspace.attachment_uri(&file_trashed_doc.id).unwrap();
        doc_trashed = patch_doc(
            &mut workspace,
            &doc_trashed.id,
            &format!("Body with [Trashed file]({trashed_uri})."),
        );

        let file_finished_doc = import_file(&mut workspace, "finished-shot.png", b"finished");
        let finished_uri = workspace.attachment_uri(&file_finished_doc.id).unwrap();
        doc_finished_done = patch_doc(
            &mut workspace,
            &doc_finished_done.id,
            &format!("Closed by done ticket.\n\n[Finished file]({finished_uri})"),
        );

        let file_open_ticket_archived_plan_doc =
            import_file(&mut workspace, "legacy-plan-note.txt", b"legacy");
        let archived_spec_uri = workspace
            .attachment_uri(&file_open_ticket_archived_plan_doc.id)
            .unwrap();
        doc_archived_spec_open_ticket = patch_doc(
            &mut workspace,
            &doc_archived_spec_open_ticket.id,
            &format!(
                "Old plan spec picked up by active work.\n\n[Legacy file]({archived_spec_uri})"
            ),
        );

        let file_open_explicit_doc = import_file(&mut workspace, "explicit-open.txt", b"explicit");
        let explicit_uri = workspace
            .attachment_uri(&file_open_explicit_doc.id)
            .unwrap();
        doc_explicit_open = patch_doc(
            &mut workspace,
            &doc_explicit_open.id,
            &format!(
                "Attached explicitly to in-progress ticket.\n\n[Explicit file]({explicit_uri})"
            ),
        );

        let file_open_mention_doc = import_file(&mut workspace, "mention-open.png", b"mention");
        let mention_uri = workspace.attachment_uri(&file_open_mention_doc.id).unwrap();
        doc_mention_open = patch_doc(
            &mut workspace,
            &doc_mention_open.id,
            &format!("Wait for {forward_ref} before shipping.\n\n[Mention file]({mention_uri})"),
        );

        let file_plan_spec = import_file(&mut workspace, "spec-diagram.png", b"spec-diagram");
        let spec_uri = workspace.attachment_uri(&file_plan_spec.id).unwrap();
        doc_plan_beta_spec = patch_doc(
            &mut workspace,
            &doc_plan_beta_spec.id,
            &format!("Checkout specification details.\n\n[Spec diagram]({spec_uri})"),
        );

        doc_unlinked_target = patch_doc(
            &mut workspace,
            &doc_unlinked_target.id,
            &format!("Plain reference to {}.", t_in_progress.reference),
        );
        doc_unlinked_mentioner = patch_doc(
            &mut workspace,
            &doc_unlinked_mentioner.id,
            &format!(
                "Doc to doc: [Unlinked target](ticketd://document/{}) and [Overlap](ticketd://document/{}) and [Trashed](ticketd://document/{}).",
                doc_unlinked_target.id, doc_overlap.id, doc_trashed.id
            ),
        );

        // Activity details and Plan-update details (kept & unkept).
        tick();
        let act_unkept = workspace
            .add_activity_with_details(
                &t_in_progress.reference,
                "Activity brief unkept",
                None,
                Some("Activity details unkept"),
                None,
            )
            .unwrap();
        let doc_act_unkept = workspace
            .show_document(&act_unkept.supporting_document_id.unwrap())
            .unwrap();

        tick();
        let act_kept = workspace
            .add_activity_with_details(
                &t_todo.reference,
                "Activity brief kept",
                None,
                Some("Activity details kept"),
                None,
            )
            .unwrap();
        let doc_act_kept = workspace
            .keep_document(&act_kept.supporting_document_id.unwrap())
            .unwrap();

        tick();
        let plan_upd_unkept = workspace
            .add_plan_update(
                &plan_alpha.id,
                "Plan update brief unkept",
                None,
                Some("Plan update details unkept"),
                None,
            )
            .unwrap();
        let doc_plan_upd_unkept = workspace
            .show_document(&plan_upd_unkept.supporting_document_id.unwrap())
            .unwrap();

        tick();
        let plan_upd_kept = workspace
            .add_plan_update(
                &plan_beta.id,
                "Plan update brief kept",
                None,
                Some("Plan update details kept"),
                None,
            )
            .unwrap();
        let doc_plan_upd_kept = workspace
            .keep_document(&plan_upd_kept.supporting_document_id.unwrap())
            .unwrap();

        // Re-open `doc_plan_alpha_only` so recent order tests `o.sequence DESC` diverging from `updated_at`.
        let doc_plan_alpha_only = open_doc(&mut workspace, &doc_plan_alpha_only.id);

        // Wire Plan links & specs.
        workspace
            .set_plan_document(&plan_alpha.id, &doc_plan_alpha_only.id, true)
            .unwrap();
        workspace
            .set_plan_document(&plan_alpha.id, &doc_plan_beta_spec.id, true)
            .unwrap();
        let plan_beta = workspace
            .set_plan_spec(&plan_beta.id, Some(&doc_plan_beta_spec.id))
            .unwrap();
        workspace
            .set_plan_document(&plan_beta.id, &doc_plan_beta_non_spec.id, true)
            .unwrap();
        workspace
            .set_plan_document(&plan_beta.id, &doc_plan_beta_newer.id, true)
            .unwrap();
        let plan_archived = workspace
            .set_plan_spec(&plan_archived.id, Some(&doc_archived_spec_open_ticket.id))
            .unwrap();
        workspace
            .set_plan_document(&plan_archived.id, &doc_archived_only.id, true)
            .unwrap();

        // Wire Tickets to Plans, statuses, bodies, and explicit `set_ticket_document`.
        workspace
            .set_plan(&t_plan_alpha.reference, Some(&plan_alpha.id), None)
            .unwrap();
        t_plan_alpha = workspace
            .change_ticket(
                &t_plan_alpha.reference,
                TicketPatch {
                    body: Some(format!(
                        "Mentions [Archived spec](ticketd://document/{}).",
                        doc_archived_spec_open_ticket.id
                    )),
                    ..Default::default()
                },
            )
            .unwrap();
        workspace
            .set_ticket_document(&t_plan_alpha.reference, &doc_plan_beta_non_spec.id, true)
            .unwrap();

        t_todo = workspace
            .change_ticket(
                &t_todo.reference,
                TicketPatch {
                    body: Some(format!(
                        "Duplicate same line: [M1](ticketd://document/{0}) and [M2](ticketd://document/{0}).\nFollows {forward_ref} and [Act](ticketd://document/{1}).",
                        doc_mention_open.id, doc_act_unkept.id
                    )),
                    ..Default::default()
                },
            )
            .unwrap();

        let t_in_progress =
            set_status(&mut workspace, &t_in_progress.reference, Status::InProgress);
        workspace
            .set_ticket_document(&t_in_progress.reference, &doc_explicit_open.id, true)
            .unwrap();
        workspace
            .set_ticket_document(&t_in_progress.reference, &doc_trashed.id, true)
            .unwrap();

        t_in_review = workspace
            .change_ticket(
                &t_in_review.reference,
                TicketPatch {
                    status: Some(Status::InReview),
                    body: Some(format!(
                        "Alpha passage: [Overlap A](ticketd://document/{0})\nBeta passage: [Overlap B](ticketd://document/{0})",
                        doc_overlap.id
                    )),
                    ..Default::default()
                },
            )
            .unwrap();
        workspace
            .set_ticket_document(&t_in_review.reference, &doc_overlap.id, true)
            .unwrap();

        t_done = workspace
            .change_ticket(
                &t_done.reference,
                TicketPatch {
                    status: Some(Status::Done),
                    body: Some(format!(
                        "Done same line: [D1](ticketd://document/{0}) and [D2](ticketd://document/{0}).",
                        doc_overlap.id
                    )),
                    ..Default::default()
                },
            )
            .unwrap();
        workspace
            .set_ticket_document(&t_done.reference, &doc_overlap.id, true)
            .unwrap();
        workspace
            .set_ticket_document(&t_done.reference, &doc_finished_done.id, true)
            .unwrap();
        workspace
            .set_ticket_document(&t_done.reference, &doc_archived_only.id, true)
            .unwrap();

        t_canceled = workspace
            .change_ticket(
                &t_canceled.reference,
                TicketPatch {
                    status: Some(Status::Canceled),
                    body: Some(format!(
                        "Canceled context: [Canceled](ticketd://document/{}).",
                        doc_finished_canceled.id
                    )),
                    ..Default::default()
                },
            )
            .unwrap();

        t_trashed = workspace
            .change_ticket(
                &t_trashed.reference,
                TicketPatch {
                    body: Some(format!(
                        "Trashed links [Only trashed](ticketd://document/{}) and [Overlap](ticketd://document/{}).",
                        doc_only_trashed_ticket.id, doc_overlap.id
                    )),
                    ..Default::default()
                },
            )
            .unwrap();
        workspace
            .set_ticket_document(&t_trashed.reference, &doc_only_trashed_ticket.id, true)
            .unwrap();
        t_trashed = workspace
            .set_trashed(&t_trashed.reference, true, None)
            .unwrap();

        // Create the later Ticket matching the forward numeric reference `T-KQ8`.
        let t_forward = workspace.create_ticket("Forward reference target").unwrap();
        assert_eq!(t_forward.reference, forward_ref);

        // Set pins and tags before archiving Plans/Projects and trashing `doc_trashed`.
        for id in [
            &doc_plan_beta_spec.id,
            &doc_finished_done.id,
            &doc_trashed.id,
        ] {
            workspace.set_document_pin(id, true).unwrap();
        }
        for id in [
            &doc_plan_alpha_only.id,
            &doc_plan_beta_spec.id,
            &doc_mention_open.id,
            &doc_overlap.id,
            &doc_finished_canceled.id,
            &doc_unlinked_target.id,
            &doc_trashed.id,
            &doc_proj_active_instr.id,
            &doc_proj_archived_instr.id,
        ] {
            workspace.set_document_tag(id, "focus", true).unwrap();
        }
        for id in [&file_plan_spec.id, &file_finished_doc.id] {
            workspace.set_attachment_tag(id, "ops", true).unwrap();
        }

        // Archive Plan and Project, and trash `doc_trashed`.
        let plan_archived = workspace
            .change_plan(&plan_archived.id, None, Some(true))
            .unwrap();
        let proj_archived = workspace
            .set_project_archived(&proj_archived.id, true)
            .unwrap();
        doc_trashed = workspace
            .set_document_trashed(&doc_trashed.id, true)
            .unwrap();

        Self {
            _dir: dir,
            workspace,
            proj_active,
            proj_archived,
            plan_alpha,
            plan_beta,
            plan_archived,
            t_plan_alpha,
            t_todo,
            t_in_progress,
            t_in_review,
            t_done,
            t_canceled,
            t_trashed,
            t_forward,
            doc_plan_alpha_only,
            doc_plan_beta_spec,
            doc_plan_beta_non_spec,
            doc_plan_beta_newer,
            doc_archived_spec_open_ticket,
            doc_archived_only,
            doc_finished_done,
            doc_finished_canceled,
            doc_explicit_open,
            doc_mention_open,
            doc_overlap,
            doc_only_trashed_ticket,
            doc_unlinked_target,
            doc_unlinked_mentioner,
            doc_trashed,
            doc_ws_topic,
            doc_proj_active_instr,
            doc_proj_archived_instr,
            doc_act_unkept,
            doc_act_kept,
            doc_plan_upd_unkept,
            doc_plan_upd_kept,
            file_plan_spec,
            file_open_ticket_archived_plan_doc,
            file_open_explicit_doc,
            file_open_mention_doc,
            file_finished_doc,
            file_trashed_doc,
        }
    }

    fn plan_ctx(plan: &Plan, spec: bool) -> DocumentPlanContext {
        DocumentPlanContext {
            id: plan.id.clone(),
            name: plan.name.clone(),
            archived: plan.archived,
            spec,
        }
    }

    fn ticket_ctx(ticket: &Ticket) -> DocumentTicketContext {
        let open = matches!(
            ticket.status,
            Status::Todo | Status::InProgress | Status::InReview
        );
        DocumentTicketContext {
            reference: ticket.reference.clone(),
            title: ticket.title.clone(),
            status: ticket.status.to_string(),
            open,
        }
    }

    fn work_plan(plan: &Plan) -> CurrentWorkPlan {
        CurrentWorkPlan {
            id: plan.id.clone(),
            name: plan.name.clone(),
        }
    }

    fn home_plan(plan: &Plan) -> AttachmentHomePlan {
        AttachmentHomePlan {
            id: plan.id.clone(),
            name: plan.name.clone(),
            archived: plan.archived,
        }
    }

    fn summary_plan_alpha_only(&self) -> DocumentSummary {
        DocumentSummary {
            id: self.doc_plan_alpha_only.id.clone(),
            heading: "Alpha notes".into(),
            origin_ticket: None,
            snippet: "Alpha plan notes.".into(),
            tags: vec!["focus".into()],
            updated_at: self.doc_plan_alpha_only.updated_at.clone(),
            plans: vec![Self::plan_ctx(&self.plan_alpha, false)],
            tickets: vec![],
            opened: true,
            pinned: false,
            summary: None,
            role: None,
            active_workflow_guide: false,
            instruction_project: None,
            instruction_mode: None,
        }
    }

    fn summary_plan_beta_spec(&self) -> DocumentSummary {
        DocumentSummary {
            id: self.doc_plan_beta_spec.id.clone(),
            heading: "Beta spec".into(),
            origin_ticket: None,
            snippet: "Checkout specification details. Spec diagram".into(),
            tags: vec!["focus".into()],
            updated_at: self.doc_plan_beta_spec.updated_at.clone(),
            plans: vec![
                Self::plan_ctx(&self.plan_beta, true),
                Self::plan_ctx(&self.plan_alpha, false),
            ],
            tickets: vec![],
            opened: true,
            pinned: true,
            summary: Some("Primary checkout specification".into()),
            role: None,
            active_workflow_guide: false,
            instruction_project: None,
            instruction_mode: None,
        }
    }

    fn summary_plan_beta_non_spec(&self) -> DocumentSummary {
        DocumentSummary {
            id: self.doc_plan_beta_non_spec.id.clone(),
            heading: "Beta non-spec".into(),
            origin_ticket: None,
            snippet: "Shared across plans.".into(),
            tags: vec![],
            updated_at: self.doc_plan_beta_non_spec.updated_at.clone(),
            plans: vec![Self::plan_ctx(&self.plan_beta, false)],
            tickets: vec![Self::ticket_ctx(&self.t_plan_alpha)],
            opened: true,
            pinned: false,
            summary: None,
            role: None,
            active_workflow_guide: false,
            instruction_project: None,
            instruction_mode: None,
        }
    }

    fn summary_plan_beta_newer(&self) -> DocumentSummary {
        DocumentSummary {
            id: self.doc_plan_beta_newer.id.clone(),
            heading: "Beta addendum".into(),
            origin_ticket: None,
            snippet: "Newer addendum for beta.".into(),
            tags: vec![],
            updated_at: self.doc_plan_beta_newer.updated_at.clone(),
            plans: vec![Self::plan_ctx(&self.plan_beta, false)],
            tickets: vec![],
            opened: true,
            pinned: false,
            summary: None,
            role: None,
            active_workflow_guide: false,
            instruction_project: None,
            instruction_mode: None,
        }
    }

    fn summary_archived_spec_open_ticket(&self) -> DocumentSummary {
        DocumentSummary {
            id: self.doc_archived_spec_open_ticket.id.clone(),
            heading: "Legacy spec with open ticket".into(),
            origin_ticket: None,
            snippet: "Old plan spec picked up by active work. Legacy file".into(),
            tags: vec![],
            updated_at: self.doc_archived_spec_open_ticket.updated_at.clone(),
            plans: vec![Self::plan_ctx(&self.plan_archived, true)],
            tickets: vec![Self::ticket_ctx(&self.t_plan_alpha)],
            opened: true,
            pinned: false,
            summary: None,
            role: None,
            active_workflow_guide: false,
            instruction_project: None,
            instruction_mode: None,
        }
    }

    fn summary_archived_only(&self) -> DocumentSummary {
        DocumentSummary {
            id: self.doc_archived_only.id.clone(),
            heading: "Shipped plan doc".into(),
            origin_ticket: None,
            snippet: "Belongs only to archived plan and done ticket.".into(),
            tags: vec![],
            updated_at: self.doc_archived_only.updated_at.clone(),
            plans: vec![Self::plan_ctx(&self.plan_archived, false)],
            tickets: vec![Self::ticket_ctx(&self.t_done)],
            opened: true,
            pinned: false,
            summary: None,
            role: None,
            active_workflow_guide: false,
            instruction_project: None,
            instruction_mode: None,
        }
    }

    fn summary_finished_done(&self) -> DocumentSummary {
        DocumentSummary {
            id: self.doc_finished_done.id.clone(),
            heading: "Done ticket doc".into(),
            origin_ticket: None,
            snippet: "Closed by done ticket. Finished file".into(),
            tags: vec![],
            updated_at: self.doc_finished_done.updated_at.clone(),
            plans: vec![],
            tickets: vec![Self::ticket_ctx(&self.t_done)],
            opened: true,
            pinned: true,
            summary: None,
            role: None,
            active_workflow_guide: false,
            instruction_project: None,
            instruction_mode: None,
        }
    }

    fn summary_finished_canceled(&self) -> DocumentSummary {
        DocumentSummary {
            id: self.doc_finished_canceled.id.clone(),
            heading: "Canceled ticket doc".into(),
            origin_ticket: None,
            snippet: "Mentioned only by canceled ticket.".into(),
            tags: vec!["focus".into()],
            updated_at: self.doc_finished_canceled.updated_at.clone(),
            plans: vec![],
            tickets: vec![Self::ticket_ctx(&self.t_canceled)],
            opened: true,
            pinned: false,
            summary: None,
            role: None,
            active_workflow_guide: false,
            instruction_project: None,
            instruction_mode: None,
        }
    }

    fn summary_explicit_open(&self) -> DocumentSummary {
        DocumentSummary {
            id: self.doc_explicit_open.id.clone(),
            heading: "Explicit open doc".into(),
            origin_ticket: None,
            snippet: "Attached explicitly to in-progress ticket. Explicit file".into(),
            tags: vec![],
            updated_at: self.doc_explicit_open.updated_at.clone(),
            plans: vec![],
            tickets: vec![Self::ticket_ctx(&self.t_in_progress)],
            opened: true,
            pinned: false,
            summary: None,
            role: None,
            active_workflow_guide: false,
            instruction_project: None,
            instruction_mode: None,
        }
    }

    fn summary_mention_open(&self) -> DocumentSummary {
        DocumentSummary {
            id: self.doc_mention_open.id.clone(),
            heading: "Mention open doc".into(),
            origin_ticket: None,
            snippet: format!(
                "Wait for {} before shipping. Mention file",
                self.t_forward.reference
            ),
            tags: vec!["focus".into()],
            updated_at: self.doc_mention_open.updated_at.clone(),
            plans: vec![],
            tickets: vec![Self::ticket_ctx(&self.t_todo)],
            opened: true,
            pinned: false,
            summary: None,
            role: None,
            active_workflow_guide: false,
            instruction_project: None,
            instruction_mode: None,
        }
    }

    fn summary_overlap(&self) -> DocumentSummary {
        DocumentSummary {
            id: self.doc_overlap.id.clone(),
            heading: "Overlapping doc".into(),
            origin_ticket: None,
            snippet: "Linked by both mention and explicit.".into(),
            tags: vec!["focus".into()],
            updated_at: self.doc_overlap.updated_at.clone(),
            plans: vec![],
            tickets: vec![
                Self::ticket_ctx(&self.t_in_review),
                Self::ticket_ctx(&self.t_done),
            ],
            opened: true,
            pinned: false,
            summary: None,
            role: None,
            active_workflow_guide: false,
            instruction_project: None,
            instruction_mode: None,
        }
    }

    fn summary_only_trashed_ticket(&self) -> DocumentSummary {
        DocumentSummary {
            id: self.doc_only_trashed_ticket.id.clone(),
            heading: "Trashed ticket only".into(),
            origin_ticket: None,
            snippet: "Only linked to a trashed ticket.".into(),
            tags: vec![],
            updated_at: self.doc_only_trashed_ticket.updated_at.clone(),
            plans: vec![],
            tickets: vec![],
            opened: true,
            pinned: false,
            summary: None,
            role: None,
            active_workflow_guide: false,
            instruction_project: None,
            instruction_mode: None,
        }
    }

    fn summary_unlinked_target(&self) -> DocumentSummary {
        DocumentSummary {
            id: self.doc_unlinked_target.id.clone(),
            heading: "Unlinked target".into(),
            origin_ticket: None,
            snippet: format!("Plain reference to {}.", self.t_in_progress.reference),
            tags: vec!["focus".into()],
            updated_at: self.doc_unlinked_target.updated_at.clone(),
            plans: vec![],
            tickets: vec![],
            opened: true,
            pinned: false,
            summary: None,
            role: None,
            active_workflow_guide: false,
            instruction_project: None,
            instruction_mode: None,
        }
    }

    fn summary_unlinked_mentioner(&self) -> DocumentSummary {
        DocumentSummary {
            id: self.doc_unlinked_mentioner.id.clone(),
            heading: "Unlinked doc mentioner".into(),
            origin_ticket: None,
            snippet: "Doc to doc: Unlinked target and Overlap and Trashed.".into(),
            tags: vec![],
            updated_at: self.doc_unlinked_mentioner.updated_at.clone(),
            plans: vec![],
            tickets: vec![],
            opened: true,
            pinned: false,
            summary: None,
            role: None,
            active_workflow_guide: false,
            instruction_project: None,
            instruction_mode: None,
        }
    }

    fn summary_trashed(&self) -> DocumentSummary {
        DocumentSummary {
            id: self.doc_trashed.id.clone(),
            heading: "Trashed pinned doc".into(),
            origin_ticket: None,
            snippet: "Body with Trashed file.".into(),
            tags: vec!["focus".into()],
            updated_at: self.doc_trashed.updated_at.clone(),
            plans: vec![],
            tickets: vec![Self::ticket_ctx(&self.t_in_progress)],
            opened: true,
            pinned: true,
            summary: None,
            role: None,
            active_workflow_guide: false,
            instruction_project: None,
            instruction_mode: None,
        }
    }

    fn summary_ws_topic(&self) -> DocumentSummary {
        DocumentSummary {
            id: self.doc_ws_topic.id.clone(),
            heading: "Instructions for Documents".into(),
            origin_ticket: None,
            snippet: "Start with a one-line summary. One heading per idea. Put open questions under To decide. Link the Document to its ticket.".into(),
            tags: vec![],
            updated_at: self.doc_ws_topic.updated_at.clone(),
            plans: vec![],
            tickets: vec![],
            opened: true,
            pinned: false,
            summary: None,
            role: Some(DocumentRole::Instructions(InstructionTopic::Documents)),
            active_workflow_guide: false,
            instruction_project: None,
            instruction_mode: None,
        }
    }

    fn summary_proj_active_instr(&self) -> DocumentSummary {
        DocumentSummary {
            id: self.doc_proj_active_instr.id.clone(),
            heading: "Instructions for tickets".into(),
            origin_ticket: None,
            snippet: "Active project ticket rule.".into(),
            tags: vec!["focus".into()],
            updated_at: self.doc_proj_active_instr.updated_at.clone(),
            plans: vec![],
            tickets: vec![],
            opened: true,
            pinned: false,
            summary: None,
            role: Some(DocumentRole::Instructions(InstructionTopic::Tickets)),
            active_workflow_guide: false,
            instruction_project: Some(DocumentInstructionProject {
                id: self.proj_active.id.clone(),
                name: self.proj_active.name.clone(),
                archived: false,
            }),
            instruction_mode: Some(InstructionMode::Append),
        }
    }

    fn summary_proj_archived_instr(&self) -> DocumentSummary {
        DocumentSummary {
            id: self.doc_proj_archived_instr.id.clone(),
            heading: "Instructions for Plans".into(),
            origin_ticket: None,
            snippet: "Legacy project plan rule.".into(),
            tags: vec!["focus".into()],
            updated_at: self.doc_proj_archived_instr.updated_at.clone(),
            plans: vec![],
            tickets: vec![],
            opened: true,
            pinned: false,
            summary: None,
            role: Some(DocumentRole::Instructions(InstructionTopic::Plans)),
            active_workflow_guide: false,
            instruction_project: Some(DocumentInstructionProject {
                id: self.proj_archived.id.clone(),
                name: self.proj_archived.name.clone(),
                archived: true,
            }),
            instruction_mode: Some(InstructionMode::Append),
        }
    }

    fn summary_act_unkept(&self) -> DocumentSummary {
        DocumentSummary {
            id: self.doc_act_unkept.id.clone(),
            heading: "Activity brief unkept".into(),
            origin_ticket: Some(self.t_in_progress.reference.clone()),
            snippet: "Activity details unkept".into(),
            tags: vec![],
            updated_at: self.doc_act_unkept.updated_at.clone(),
            plans: vec![],
            tickets: vec![Self::ticket_ctx(&self.t_todo)],
            opened: false,
            pinned: false,
            summary: None,
            role: None,
            active_workflow_guide: false,
            instruction_project: None,
            instruction_mode: None,
        }
    }

    fn summary_act_kept(&self) -> DocumentSummary {
        DocumentSummary {
            id: self.doc_act_kept.id.clone(),
            heading: "Activity brief kept".into(),
            origin_ticket: Some(self.t_todo.reference.clone()),
            snippet: "Activity details kept".into(),
            tags: vec![],
            updated_at: self.doc_act_kept.updated_at.clone(),
            plans: vec![],
            tickets: vec![],
            opened: false,
            pinned: false,
            summary: None,
            role: None,
            active_workflow_guide: false,
            instruction_project: None,
            instruction_mode: None,
        }
    }

    fn summary_plan_upd_unkept(&self) -> DocumentSummary {
        DocumentSummary {
            id: self.doc_plan_upd_unkept.id.clone(),
            heading: "Plan update brief unkept".into(),
            origin_ticket: None,
            snippet: "Plan update details unkept".into(),
            tags: vec![],
            updated_at: self.doc_plan_upd_unkept.updated_at.clone(),
            plans: vec![],
            tickets: vec![],
            opened: false,
            pinned: false,
            summary: None,
            role: None,
            active_workflow_guide: false,
            instruction_project: None,
            instruction_mode: None,
        }
    }

    fn summary_plan_upd_kept(&self) -> DocumentSummary {
        DocumentSummary {
            id: self.doc_plan_upd_kept.id.clone(),
            heading: "Plan update brief kept".into(),
            origin_ticket: None,
            snippet: "Plan update details kept".into(),
            tags: vec![],
            updated_at: self.doc_plan_upd_kept.updated_at.clone(),
            plans: vec![],
            tickets: vec![],
            opened: false,
            pinned: false,
            summary: None,
            role: None,
            active_workflow_guide: false,
            instruction_project: None,
            instruction_mode: None,
        }
    }

    fn browse_row(
        attachment: &Attachment,
        tags: Vec<String>,
        family: AttachmentFamily,
        home: Option<AttachmentHome>,
    ) -> AttachmentBrowseRow {
        AttachmentBrowseRow {
            attachment: attachment.clone(),
            tags,
            family,
            missing: false,
            pdf_pages: None,
            home,
            used_in: 1,
            legacy_drafts_pending: false,
            opened: false,
            last_opened_at: None,
        }
    }
}

#[test]
fn document_link_parity_across_all_workspace_reads() {
    let fixture = ParityFixture::seed();
    let default_filter = LibraryTagFilter::default();
    let focus_filter = LibraryTagFilter {
        tags: vec!["FOCUS".into()],
        ..Default::default()
    };
    let untagged_filter = LibraryTagFilter {
        untagged: true,
        ..Default::default()
    };

    // 1. current_work (include_support = false and true)
    let expected_beta_group = CurrentWorkGroup {
        plan: Some(ParityFixture::work_plan(&fixture.plan_beta)),
        documents: vec![
            fixture.summary_plan_beta_spec(),
            fixture.summary_plan_beta_newer(),
            fixture.summary_plan_beta_non_spec(),
        ],
    };
    let expected_alpha_group = CurrentWorkGroup {
        plan: Some(ParityFixture::work_plan(&fixture.plan_alpha)),
        documents: vec![
            fixture.summary_archived_spec_open_ticket(),
            fixture.summary_plan_alpha_only(),
        ],
    };
    let expected_open_group = |include_support: bool| {
        let mut documents = vec![
            fixture.summary_mention_open(),
            fixture.summary_explicit_open(),
            fixture.summary_overlap(),
        ];
        if include_support {
            documents.insert(0, fixture.summary_act_unkept());
        }
        CurrentWorkGroup {
            plan: None,
            documents,
        }
    };
    let expected_instructions = vec![
        fixture.summary_ws_topic(),
        fixture.summary_proj_active_instr(),
    ];

    assert_eq!(
        fixture.workspace.current_work(false).unwrap(),
        CurrentWork {
            groups: vec![
                expected_beta_group.clone(),
                expected_alpha_group.clone(),
                expected_open_group(false),
            ],
            instructions: expected_instructions.clone(),
            finished: 4,
            unlinked: 5,
            trashed: 1,
        }
    );
    assert_eq!(
        fixture.workspace.current_work(true).unwrap(),
        CurrentWork {
            groups: vec![
                expected_beta_group,
                expected_alpha_group,
                expected_open_group(true),
            ],
            instructions: expected_instructions,
            finished: 4,
            unlinked: 6,
            trashed: 1,
        }
    );

    // 2. current_work_filtered (`focus` and `untagged`)
    assert_eq!(
        fixture
            .workspace
            .current_work_filtered(false, &focus_filter)
            .unwrap(),
        CurrentWork {
            groups: vec![
                CurrentWorkGroup {
                    plan: Some(ParityFixture::work_plan(&fixture.plan_beta)),
                    documents: vec![fixture.summary_plan_beta_spec()],
                },
                CurrentWorkGroup {
                    plan: Some(ParityFixture::work_plan(&fixture.plan_alpha)),
                    documents: vec![fixture.summary_plan_alpha_only()],
                },
                CurrentWorkGroup {
                    plan: None,
                    documents: vec![fixture.summary_mention_open(), fixture.summary_overlap()],
                },
            ],
            instructions: vec![fixture.summary_proj_active_instr()],
            finished: 2,
            unlinked: 1,
            trashed: 1,
        }
    );
    assert_eq!(
        fixture
            .workspace
            .current_work_filtered(false, &untagged_filter)
            .unwrap(),
        CurrentWork {
            groups: vec![
                CurrentWorkGroup {
                    plan: Some(ParityFixture::work_plan(&fixture.plan_alpha)),
                    documents: vec![fixture.summary_archived_spec_open_ticket()],
                },
                CurrentWorkGroup {
                    plan: Some(ParityFixture::work_plan(&fixture.plan_beta)),
                    documents: vec![
                        fixture.summary_plan_beta_newer(),
                        fixture.summary_plan_beta_non_spec(),
                    ],
                },
                CurrentWorkGroup {
                    plan: None,
                    documents: vec![fixture.summary_explicit_open()],
                },
            ],
            instructions: vec![fixture.summary_ws_topic()],
            finished: 2,
            unlinked: 4,
            trashed: 0,
        }
    );

    // 3. finished_documents_filtered
    let expected_finished = vec![
        fixture.summary_finished_done(),
        fixture.summary_proj_archived_instr(),
        fixture.summary_finished_canceled(),
        fixture.summary_archived_only(),
    ];
    assert_eq!(
        fixture
            .workspace
            .finished_documents_filtered(50, 0, false, &default_filter)
            .unwrap(),
        expected_finished
    );
    assert_eq!(
        fixture
            .workspace
            .finished_documents_filtered(2, 1, false, &default_filter)
            .unwrap(),
        expected_finished[1..3]
    );
    assert_eq!(
        fixture
            .workspace
            .finished_documents_filtered(50, 0, false, &focus_filter)
            .unwrap(),
        vec![
            fixture.summary_proj_archived_instr(),
            fixture.summary_finished_canceled(),
        ]
    );
    assert_eq!(
        fixture
            .workspace
            .finished_documents_filtered(50, 0, false, &untagged_filter)
            .unwrap(),
        vec![
            fixture.summary_finished_done(),
            fixture.summary_archived_only(),
        ]
    );

    // 4. unlinked_documents_filtered (include_support = false / true, filters)
    let expected_unlinked_without_support = vec![
        fixture.summary_plan_upd_kept(),
        fixture.summary_act_kept(),
        fixture.summary_unlinked_mentioner(),
        fixture.summary_unlinked_target(),
        fixture.summary_only_trashed_ticket(),
    ];
    let expected_unlinked_with_support = vec![
        fixture.summary_plan_upd_kept(),
        fixture.summary_plan_upd_unkept(),
        fixture.summary_act_kept(),
        fixture.summary_unlinked_mentioner(),
        fixture.summary_unlinked_target(),
        fixture.summary_only_trashed_ticket(),
    ];
    assert_eq!(
        fixture
            .workspace
            .unlinked_documents_filtered(50, 0, false, &default_filter)
            .unwrap(),
        expected_unlinked_without_support
    );
    assert_eq!(
        fixture
            .workspace
            .unlinked_documents_filtered(50, 0, true, &default_filter)
            .unwrap(),
        expected_unlinked_with_support
    );
    assert_eq!(
        fixture
            .workspace
            .unlinked_documents_filtered(50, 0, false, &focus_filter)
            .unwrap(),
        vec![fixture.summary_unlinked_target()]
    );
    assert_eq!(
        fixture
            .workspace
            .unlinked_documents_filtered(2, 2, false, &untagged_filter)
            .unwrap(),
        vec![
            fixture.summary_unlinked_mentioner(),
            fixture.summary_only_trashed_ticket(),
        ]
    );

    // 5. recent_documents_filtered (`o.sequence DESC`, then unopened by `d.created_at DESC`)
    let expected_opened_recent = vec![
        fixture.summary_plan_alpha_only(), // Re-opened last -> highest `sequence`
        fixture.summary_proj_archived_instr(),
        fixture.summary_proj_active_instr(),
        fixture.summary_ws_topic(),
        fixture.summary_unlinked_mentioner(),
        fixture.summary_unlinked_target(),
        fixture.summary_only_trashed_ticket(),
        fixture.summary_overlap(),
        fixture.summary_mention_open(),
        fixture.summary_explicit_open(),
        fixture.summary_finished_canceled(),
        fixture.summary_finished_done(),
        fixture.summary_archived_only(),
        fixture.summary_archived_spec_open_ticket(),
        fixture.summary_plan_beta_newer(),
        fixture.summary_plan_beta_non_spec(),
        fixture.summary_plan_beta_spec(),
    ];
    let mut expected_recent_false = expected_opened_recent.clone();
    expected_recent_false.push(fixture.summary_plan_upd_kept());
    expected_recent_false.push(fixture.summary_act_kept());

    let mut expected_recent_true = expected_opened_recent;
    expected_recent_true.push(fixture.summary_plan_upd_kept());
    expected_recent_true.push(fixture.summary_plan_upd_unkept());
    expected_recent_true.push(fixture.summary_act_kept());
    expected_recent_true.push(fixture.summary_act_unkept());

    assert_eq!(
        fixture
            .workspace
            .recent_documents_filtered(50, 0, false, &default_filter)
            .unwrap(),
        expected_recent_false
    );
    assert_eq!(
        fixture
            .workspace
            .recent_documents_filtered(50, 0, true, &default_filter)
            .unwrap(),
        expected_recent_true
    );
    assert_eq!(
        fixture
            .workspace
            .recent_documents_filtered(50, 0, false, &focus_filter)
            .unwrap(),
        vec![
            fixture.summary_plan_alpha_only(),
            fixture.summary_proj_archived_instr(),
            fixture.summary_proj_active_instr(),
            fixture.summary_unlinked_target(),
            fixture.summary_overlap(),
            fixture.summary_mention_open(),
            fixture.summary_finished_canceled(),
            fixture.summary_plan_beta_spec(),
        ]
    );

    // 6. all_documents_filtered (`d.updated_at DESC, d.id`)
    let expected_all_true = vec![
        fixture.summary_plan_upd_kept(),
        fixture.summary_plan_upd_unkept(),
        fixture.summary_act_kept(),
        fixture.summary_act_unkept(),
        fixture.summary_unlinked_mentioner(),
        fixture.summary_unlinked_target(),
        fixture.summary_plan_beta_spec(),
        fixture.summary_mention_open(),
        fixture.summary_explicit_open(),
        fixture.summary_archived_spec_open_ticket(),
        fixture.summary_finished_done(),
        fixture.summary_proj_archived_instr(),
        fixture.summary_proj_active_instr(),
        fixture.summary_ws_topic(),
        fixture.summary_only_trashed_ticket(),
        fixture.summary_overlap(),
        fixture.summary_finished_canceled(),
        fixture.summary_archived_only(),
        fixture.summary_plan_beta_newer(),
        fixture.summary_plan_beta_non_spec(),
        fixture.summary_plan_alpha_only(),
    ];
    let expected_all_false: Vec<_> = expected_all_true
        .iter()
        .filter(|doc| {
            doc.id != fixture.doc_plan_upd_unkept.id && doc.id != fixture.doc_act_unkept.id
        })
        .cloned()
        .collect();
    assert_eq!(
        fixture
            .workspace
            .all_documents_filtered(50, 0, false, &default_filter)
            .unwrap(),
        expected_all_false
    );
    assert_eq!(
        fixture
            .workspace
            .all_documents_filtered(50, 0, true, &default_filter)
            .unwrap(),
        expected_all_true
    );
    assert_eq!(
        fixture
            .workspace
            .all_documents_filtered(50, 0, false, &focus_filter)
            .unwrap(),
        vec![
            fixture.summary_unlinked_target(),
            fixture.summary_plan_beta_spec(),
            fixture.summary_mention_open(),
            fixture.summary_proj_archived_instr(),
            fixture.summary_proj_active_instr(),
            fixture.summary_overlap(),
            fixture.summary_finished_canceled(),
            fixture.summary_plan_alpha_only(),
        ]
    );

    // 7. pinned_documents_filtered (`d.trashed = 0`, ordered by `d.id`)
    let mut expected_pins = vec![
        fixture.summary_plan_beta_spec(),
        fixture.summary_finished_done(),
    ];
    expected_pins.sort_by(|a, b| a.id.cmp(&b.id));
    assert_eq!(
        fixture
            .workspace
            .pinned_documents_filtered(50, 0, &default_filter)
            .unwrap(),
        expected_pins
    );
    assert_eq!(
        fixture
            .workspace
            .pinned_documents_filtered(50, 0, &focus_filter)
            .unwrap(),
        vec![fixture.summary_plan_beta_spec()]
    );
    assert_eq!(
        fixture
            .workspace
            .pinned_documents_filtered(50, 0, &untagged_filter)
            .unwrap(),
        vec![fixture.summary_finished_done()]
    );

    // 8. trashed_documents_filtered
    assert_eq!(
        fixture
            .workspace
            .trashed_documents_filtered(50, 0, &default_filter)
            .unwrap(),
        vec![fixture.summary_trashed()]
    );
    assert_eq!(
        fixture
            .workspace
            .trashed_documents_filtered(50, 0, &focus_filter)
            .unwrap(),
        vec![fixture.summary_trashed()]
    );
    assert!(
        fixture
            .workspace
            .trashed_documents_filtered(50, 0, &untagged_filter)
            .unwrap()
            .is_empty()
    );

    // 9. document_row (live, details, instruction, trashed)
    for expected in [
        fixture.summary_plan_beta_spec(),
        fixture.summary_overlap(),
        fixture.summary_only_trashed_ticket(),
        fixture.summary_unlinked_target(),
        fixture.summary_archived_spec_open_ticket(),
        fixture.summary_proj_archived_instr(),
        fixture.summary_act_unkept(),
        fixture.summary_act_kept(),
        fixture.summary_plan_upd_unkept(),
        fixture.summary_plan_upd_kept(),
        fixture.summary_trashed(),
    ] {
        assert_eq!(
            fixture.workspace.document_row(&expected.id).unwrap(),
            expected
        );
    }

    // 10. document_backlinks (`explicit = 0` only, duplicate same-line collapsed, trashed ticket included, doc-to-doc excluded)
    let actual_overlap_backlinks: Vec<ExpectedBacklink> = fixture
        .workspace
        .document_backlinks(&fixture.doc_overlap.id, 50, 0)
        .unwrap()
        .iter()
        .map(ExpectedBacklink::from)
        .collect();
    let expected_overlap_backlinks = vec![
        ExpectedBacklink {
            source_reference: fixture.t_in_review.reference.clone(),
            source_title: "In review ticket".into(),
            passage: format!(
                "Alpha passage: [Overlap A](ticketd://document/{})",
                fixture.doc_overlap.id
            ),
            source_trashed: false,
        },
        ExpectedBacklink {
            source_reference: fixture.t_in_review.reference.clone(),
            source_title: "In review ticket".into(),
            passage: format!(
                "Beta passage: [Overlap B](ticketd://document/{})",
                fixture.doc_overlap.id
            ),
            source_trashed: false,
        },
        ExpectedBacklink {
            source_reference: fixture.t_done.reference.clone(),
            source_title: "Done ticket".into(),
            passage: format!(
                "Done same line: [D1](ticketd://document/{0}) and [D2](ticketd://document/{0}).",
                fixture.doc_overlap.id
            ),
            source_trashed: false,
        },
        ExpectedBacklink {
            source_reference: fixture.t_trashed.reference.clone(),
            source_title: "Trashed ticket".into(),
            passage: format!(
                "Trashed links [Only trashed](ticketd://document/{}) and [Overlap](ticketd://document/{}).",
                fixture.doc_only_trashed_ticket.id, fixture.doc_overlap.id
            ),
            source_trashed: true,
        },
    ];
    assert_eq!(actual_overlap_backlinks, expected_overlap_backlinks);
    assert_eq!(
        fixture
            .workspace
            .document_backlinks(&fixture.doc_overlap.id, 2, 0)
            .unwrap()
            .iter()
            .map(ExpectedBacklink::from)
            .collect::<Vec<_>>(),
        expected_overlap_backlinks[..2]
    );
    assert_eq!(
        fixture
            .workspace
            .document_backlinks(&fixture.doc_overlap.id, 2, 2)
            .unwrap()
            .iter()
            .map(ExpectedBacklink::from)
            .collect::<Vec<_>>(),
        expected_overlap_backlinks[2..]
    );
    assert!(
        fixture
            .workspace
            .document_backlinks(&fixture.doc_explicit_open.id, 50, 0)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        fixture
            .workspace
            .document_backlinks(&fixture.doc_mention_open.id, 50, 0)
            .unwrap()
            .iter()
            .map(ExpectedBacklink::from)
            .collect::<Vec<_>>(),
        vec![ExpectedBacklink {
            source_reference: fixture.t_todo.reference.clone(),
            source_title: "Todo ticket".into(),
            passage: format!(
                "Duplicate same line: [M1](ticketd://document/{0}) and [M2](ticketd://document/{0}).",
                fixture.doc_mention_open.id
            ),
            source_trashed: false,
        }]
    );
    assert_eq!(
        fixture
            .workspace
            .document_backlinks(&fixture.doc_only_trashed_ticket.id, 50, 0)
            .unwrap()
            .iter()
            .map(ExpectedBacklink::from)
            .collect::<Vec<_>>(),
        vec![ExpectedBacklink {
            source_reference: fixture.t_trashed.reference.clone(),
            source_title: "Trashed ticket".into(),
            passage: format!(
                "Trashed links [Only trashed](ticketd://document/{}) and [Overlap](ticketd://document/{}).",
                fixture.doc_only_trashed_ticket.id, fixture.doc_overlap.id
            ),
            source_trashed: true,
        }]
    );
    assert!(
        fixture
            .workspace
            .document_backlinks(&fixture.doc_unlinked_target.id, 50, 0)
            .unwrap()
            .is_empty()
    );

    // 11. current_work_attachments_filtered
    let row_plan_spec = ParityFixture::browse_row(
        &fixture.file_plan_spec,
        vec!["ops".into()],
        AttachmentFamily::Image,
        Some(AttachmentHome::Document {
            id: fixture.doc_plan_beta_spec.id.clone(),
            title: "Beta spec".into(),
            plan: Some(ParityFixture::home_plan(&fixture.plan_beta)),
            spec: true,
        }),
    );
    let row_open_mention = ParityFixture::browse_row(
        &fixture.file_open_mention_doc,
        vec![],
        AttachmentFamily::Image,
        Some(AttachmentHome::Document {
            id: fixture.doc_mention_open.id.clone(),
            title: "Mention open doc".into(),
            plan: None,
            spec: false,
        }),
    );
    let row_open_explicit = ParityFixture::browse_row(
        &fixture.file_open_explicit_doc,
        vec![],
        AttachmentFamily::Text,
        Some(AttachmentHome::Document {
            id: fixture.doc_explicit_open.id.clone(),
            title: "Explicit open doc".into(),
            plan: None,
            spec: false,
        }),
    );
    let row_archived_spec_open_ticket = ParityFixture::browse_row(
        &fixture.file_open_ticket_archived_plan_doc,
        vec![],
        AttachmentFamily::Text,
        Some(AttachmentHome::Document {
            id: fixture.doc_archived_spec_open_ticket.id.clone(),
            title: "Legacy spec with open ticket".into(),
            plan: Some(ParityFixture::home_plan(&fixture.plan_archived)),
            spec: true,
        }),
    );
    let row_finished = ParityFixture::browse_row(
        &fixture.file_finished_doc,
        vec!["ops".into()],
        AttachmentFamily::Image,
        Some(AttachmentHome::Document {
            id: fixture.doc_finished_done.id.clone(),
            title: "Done ticket doc".into(),
            plan: None,
            spec: false,
        }),
    );

    assert_eq!(
        fixture
            .workspace
            .current_work_attachments_filtered(AttachmentBrowseType::All, &default_filter)
            .unwrap(),
        AttachmentCurrentWork {
            groups: vec![
                AttachmentWorkGroup {
                    plan: Some(ParityFixture::home_plan(&fixture.plan_beta)),
                    files: vec![row_plan_spec.clone()],
                },
                AttachmentWorkGroup {
                    plan: Some(ParityFixture::home_plan(&fixture.plan_archived)),
                    files: vec![row_archived_spec_open_ticket],
                },
                AttachmentWorkGroup {
                    plan: None,
                    files: vec![row_open_mention, row_open_explicit],
                },
            ],
            current: 4,
            finished: 1,
            unused: 1,
            unused_size_bytes: 7, // b"trashed".len()
        }
    );

    let ops_filter = LibraryTagFilter {
        tags: vec!["ops".into()],
        ..Default::default()
    };
    assert_eq!(
        fixture
            .workspace
            .current_work_attachments_filtered(AttachmentBrowseType::Pictures, &ops_filter)
            .unwrap(),
        AttachmentCurrentWork {
            groups: vec![AttachmentWorkGroup {
                plan: Some(ParityFixture::home_plan(&fixture.plan_beta)),
                files: vec![row_plan_spec],
            }],
            current: 1,
            finished: 1,
            unused: 0,
            unused_size_bytes: 0,
        }
    );

    // 12. attachment_stack_page (AttachmentStackScope::Finished)
    let finished_page: AttachmentStackPage = fixture
        .workspace
        .attachment_stack_page(
            AttachmentStackScope::Finished,
            AttachmentBrowseType::All,
            10,
            0,
            &default_filter,
        )
        .unwrap();
    assert_eq!(finished_page.rows, vec![row_finished.clone()]);
    assert_eq!(finished_page.next_offset, None);

    let finished_filtered: AttachmentStackPage = fixture
        .workspace
        .attachment_stack_page(
            AttachmentStackScope::Finished,
            AttachmentBrowseType::Pictures,
            10,
            0,
            &ops_filter,
        )
        .unwrap();
    assert_eq!(finished_filtered.rows, vec![row_finished.clone()]);
    assert_eq!(finished_filtered.next_offset, None);

    assert_eq!(
        fixture
            .workspace
            .finished_attachments_filtered(AttachmentBrowseType::All, 10, 0, &default_filter)
            .unwrap(),
        vec![row_finished]
    );
    assert_eq!(
        fixture
            .workspace
            .unused_attachments_filtered(AttachmentBrowseType::All, 10, 0, &default_filter)
            .unwrap(),
        vec![ParityFixture::browse_row(
            &fixture.file_trashed_doc,
            vec![],
            AttachmentFamily::Image,
            None,
        )]
    );

    // 13. context_links & 14. context_backlinks (doc-to-doc, explicit + mention, forward numeric Ticket refs)
    let mut expected_doc_to_doc_links = vec![
        ExpectedContextLink {
            activity_id: None,
            source_id: fixture.doc_unlinked_mentioner.id.clone(),
            target_id: fixture.doc_unlinked_target.id.clone(),
            source_kind: "document".into(),
            target_kind: "document".into(),
            passage: format!(
                "Doc to doc: [Unlinked target](ticketd://document/{}) and [Overlap](ticketd://document/{}) and [Trashed](ticketd://document/{}).",
                fixture.doc_unlinked_target.id, fixture.doc_overlap.id, fixture.doc_trashed.id
            ),
            source_label: "Unlinked doc mentioner".into(),
            target_label: "Unlinked target".into(),
            source_trashed: false,
            target_trashed: false,
            explicit: false,
            has_origin: true,
            has_link_origin: false,
            target_created_at: Some(fixture.doc_unlinked_target.created_at.clone()),
        },
        ExpectedContextLink {
            activity_id: None,
            source_id: fixture.doc_unlinked_mentioner.id.clone(),
            target_id: fixture.doc_overlap.id.clone(),
            source_kind: "document".into(),
            target_kind: "document".into(),
            passage: format!(
                "Doc to doc: [Unlinked target](ticketd://document/{}) and [Overlap](ticketd://document/{}) and [Trashed](ticketd://document/{}).",
                fixture.doc_unlinked_target.id, fixture.doc_overlap.id, fixture.doc_trashed.id
            ),
            source_label: "Unlinked doc mentioner".into(),
            target_label: "Overlapping doc".into(),
            source_trashed: false,
            target_trashed: false,
            explicit: false,
            has_origin: true,
            has_link_origin: false,
            target_created_at: Some(fixture.doc_overlap.created_at.clone()),
        },
        ExpectedContextLink {
            activity_id: None,
            source_id: fixture.doc_unlinked_mentioner.id.clone(),
            target_id: fixture.doc_trashed.id.clone(),
            source_kind: "document".into(),
            target_kind: "document".into(),
            passage: format!(
                "Doc to doc: [Unlinked target](ticketd://document/{}) and [Overlap](ticketd://document/{}) and [Trashed](ticketd://document/{}).",
                fixture.doc_unlinked_target.id, fixture.doc_overlap.id, fixture.doc_trashed.id
            ),
            source_label: "Unlinked doc mentioner".into(),
            target_label: "Trashed pinned doc".into(),
            source_trashed: false,
            target_trashed: true,
            explicit: false,
            has_origin: true,
            has_link_origin: false,
            target_created_at: Some(fixture.doc_trashed.created_at.clone()),
        },
    ];
    expected_doc_to_doc_links.sort_by(|a, b| a.target_id.cmp(&b.target_id));
    let actual_doc_to_doc_links: Vec<ExpectedContextLink> = fixture
        .workspace
        .context_links(&fixture.doc_unlinked_mentioner.id, 50, 0)
        .unwrap()
        .iter()
        .map(ExpectedContextLink::from)
        .collect();
    assert_eq!(actual_doc_to_doc_links, expected_doc_to_doc_links);

    // Forward numeric Ticket reference from Document & Ticket -> `t_forward`.
    let actual_doc_forward_links: Vec<ExpectedContextLink> = fixture
        .workspace
        .context_links(&fixture.doc_mention_open.id, 50, 0)
        .unwrap()
        .iter()
        .map(ExpectedContextLink::from)
        .collect();
    assert_eq!(
        actual_doc_forward_links,
        vec![ExpectedContextLink {
            activity_id: None,
            source_id: fixture.doc_mention_open.id.clone(),
            target_id: fixture.t_forward.id.clone(),
            source_kind: "document".into(),
            target_kind: "ticket".into(),
            passage: format!("Wait for {} before shipping.", fixture.t_forward.reference),
            source_label: "Mention open doc".into(),
            target_label: fixture.t_forward.reference.clone(),
            source_trashed: false,
            target_trashed: false,
            explicit: false,
            has_origin: false,
            has_link_origin: false,
            target_created_at: None,
        }]
    );

    let mut expected_todo_links = vec![
        ExpectedContextLink {
            activity_id: None,
            source_id: fixture.t_todo.id.clone(),
            target_id: fixture.doc_mention_open.id.clone(),
            source_kind: "ticket".into(),
            target_kind: "document".into(),
            passage: format!(
                "Duplicate same line: [M1](ticketd://document/{0}) and [M2](ticketd://document/{0}).",
                fixture.doc_mention_open.id
            ),
            source_label: fixture.t_todo.reference.clone(),
            target_label: "Mention open doc".into(),
            source_trashed: false,
            target_trashed: false,
            explicit: false,
            has_origin: true,
            has_link_origin: false,
            target_created_at: Some(fixture.doc_mention_open.created_at.clone()),
        },
        ExpectedContextLink {
            activity_id: None,
            source_id: fixture.t_todo.id.clone(),
            target_id: fixture.doc_act_unkept.id.clone(),
            source_kind: "ticket".into(),
            target_kind: "document".into(),
            passage: format!(
                "Follows {} and [Act](ticketd://document/{}).",
                fixture.t_forward.reference, fixture.doc_act_unkept.id
            ),
            source_label: fixture.t_todo.reference.clone(),
            target_label: "Activity brief unkept".into(),
            source_trashed: false,
            target_trashed: false,
            explicit: false,
            has_origin: true,
            has_link_origin: false,
            target_created_at: Some(fixture.doc_act_unkept.created_at.clone()),
        },
        ExpectedContextLink {
            activity_id: None,
            source_id: fixture.t_todo.id.clone(),
            target_id: fixture.t_forward.id.clone(),
            source_kind: "ticket".into(),
            target_kind: "ticket".into(),
            passage: format!(
                "Follows {} and [Act](ticketd://document/{}).",
                fixture.t_forward.reference, fixture.doc_act_unkept.id
            ),
            source_label: fixture.t_todo.reference.clone(),
            target_label: fixture.t_forward.reference.clone(),
            source_trashed: false,
            target_trashed: false,
            explicit: false,
            has_origin: false,
            has_link_origin: false,
            target_created_at: None,
        },
    ];
    expected_todo_links.sort_by(|a, b| {
        a.target_id
            .cmp(&b.target_id)
            .then_with(|| a.passage.cmp(&b.passage))
    });
    let actual_todo_links: Vec<ExpectedContextLink> = fixture
        .workspace
        .context_links(&fixture.t_todo.reference, 50, 0)
        .unwrap()
        .iter()
        .map(ExpectedContextLink::from)
        .collect();
    assert_eq!(actual_todo_links, expected_todo_links);

    let mut expected_forward_backlinks = vec![
        ExpectedContextLink {
            activity_id: None,
            source_id: fixture.doc_mention_open.id.clone(),
            target_id: fixture.t_forward.id.clone(),
            source_kind: "document".into(),
            target_kind: "ticket".into(),
            passage: format!("Wait for {} before shipping.", fixture.t_forward.reference),
            source_label: "Mention open doc".into(),
            target_label: fixture.t_forward.reference.clone(),
            source_trashed: false,
            target_trashed: false,
            explicit: false,
            has_origin: false,
            has_link_origin: false,
            target_created_at: None,
        },
        ExpectedContextLink {
            activity_id: None,
            source_id: fixture.t_todo.id.clone(),
            target_id: fixture.t_forward.id.clone(),
            source_kind: "ticket".into(),
            target_kind: "ticket".into(),
            passage: format!(
                "Follows {} and [Act](ticketd://document/{}).",
                fixture.t_forward.reference, fixture.doc_act_unkept.id
            ),
            source_label: fixture.t_todo.reference.clone(),
            target_label: fixture.t_forward.reference.clone(),
            source_trashed: false,
            target_trashed: false,
            explicit: false,
            has_origin: false,
            has_link_origin: false,
            target_created_at: None,
        },
    ];
    expected_forward_backlinks.sort_by(|a, b| a.source_id.cmp(&b.source_id));
    let actual_forward_backlinks: Vec<ExpectedContextLink> = fixture
        .workspace
        .context_backlinks(&fixture.t_forward.reference, 50, 0)
        .unwrap()
        .iter()
        .map(ExpectedContextLink::from)
        .collect();
    assert_eq!(actual_forward_backlinks, expected_forward_backlinks);

    // context_backlinks on `doc_overlap` includes explicit links, mention passages, trashed ticket, AND doc-to-doc mention.
    let mut expected_overlap_context_backlinks = vec![
        ExpectedContextLink {
            activity_id: None,
            source_id: fixture.t_in_review.id.clone(),
            target_id: fixture.doc_overlap.id.clone(),
            source_kind: "ticket".into(),
            target_kind: "document".into(),
            passage: String::new(),
            source_label: fixture.t_in_review.reference.clone(),
            target_label: "Overlapping doc".into(),
            source_trashed: false,
            target_trashed: false,
            explicit: true,
            has_origin: true,
            has_link_origin: true,
            target_created_at: Some(fixture.doc_overlap.created_at.clone()),
        },
        ExpectedContextLink {
            activity_id: None,
            source_id: fixture.t_in_review.id.clone(),
            target_id: fixture.doc_overlap.id.clone(),
            source_kind: "ticket".into(),
            target_kind: "document".into(),
            passage: format!(
                "Alpha passage: [Overlap A](ticketd://document/{})",
                fixture.doc_overlap.id
            ),
            source_label: fixture.t_in_review.reference.clone(),
            target_label: "Overlapping doc".into(),
            source_trashed: false,
            target_trashed: false,
            explicit: false,
            has_origin: true,
            has_link_origin: false,
            target_created_at: Some(fixture.doc_overlap.created_at.clone()),
        },
        ExpectedContextLink {
            activity_id: None,
            source_id: fixture.t_in_review.id.clone(),
            target_id: fixture.doc_overlap.id.clone(),
            source_kind: "ticket".into(),
            target_kind: "document".into(),
            passage: format!(
                "Beta passage: [Overlap B](ticketd://document/{})",
                fixture.doc_overlap.id
            ),
            source_label: fixture.t_in_review.reference.clone(),
            target_label: "Overlapping doc".into(),
            source_trashed: false,
            target_trashed: false,
            explicit: false,
            has_origin: true,
            has_link_origin: false,
            target_created_at: Some(fixture.doc_overlap.created_at.clone()),
        },
        ExpectedContextLink {
            activity_id: None,
            source_id: fixture.t_done.id.clone(),
            target_id: fixture.doc_overlap.id.clone(),
            source_kind: "ticket".into(),
            target_kind: "document".into(),
            passage: String::new(),
            source_label: fixture.t_done.reference.clone(),
            target_label: "Overlapping doc".into(),
            source_trashed: false,
            target_trashed: false,
            explicit: true,
            has_origin: true,
            has_link_origin: true,
            target_created_at: Some(fixture.doc_overlap.created_at.clone()),
        },
        ExpectedContextLink {
            activity_id: None,
            source_id: fixture.t_done.id.clone(),
            target_id: fixture.doc_overlap.id.clone(),
            source_kind: "ticket".into(),
            target_kind: "document".into(),
            passage: format!(
                "Done same line: [D1](ticketd://document/{0}) and [D2](ticketd://document/{0}).",
                fixture.doc_overlap.id
            ),
            source_label: fixture.t_done.reference.clone(),
            target_label: "Overlapping doc".into(),
            source_trashed: false,
            target_trashed: false,
            explicit: false,
            has_origin: true,
            has_link_origin: false,
            target_created_at: Some(fixture.doc_overlap.created_at.clone()),
        },
        ExpectedContextLink {
            activity_id: None,
            source_id: fixture.t_trashed.id.clone(),
            target_id: fixture.doc_overlap.id.clone(),
            source_kind: "ticket".into(),
            target_kind: "document".into(),
            passage: format!(
                "Trashed links [Only trashed](ticketd://document/{}) and [Overlap](ticketd://document/{}).",
                fixture.doc_only_trashed_ticket.id, fixture.doc_overlap.id
            ),
            source_label: fixture.t_trashed.reference.clone(),
            target_label: "Overlapping doc".into(),
            source_trashed: true,
            target_trashed: false,
            explicit: false,
            has_origin: true,
            has_link_origin: false,
            target_created_at: Some(fixture.doc_overlap.created_at.clone()),
        },
        ExpectedContextLink {
            activity_id: None,
            source_id: fixture.doc_unlinked_mentioner.id.clone(),
            target_id: fixture.doc_overlap.id.clone(),
            source_kind: "document".into(),
            target_kind: "document".into(),
            passage: format!(
                "Doc to doc: [Unlinked target](ticketd://document/{}) and [Overlap](ticketd://document/{}) and [Trashed](ticketd://document/{}).",
                fixture.doc_unlinked_target.id, fixture.doc_overlap.id, fixture.doc_trashed.id
            ),
            source_label: "Unlinked doc mentioner".into(),
            target_label: "Overlapping doc".into(),
            source_trashed: false,
            target_trashed: false,
            explicit: false,
            has_origin: true,
            has_link_origin: false,
            target_created_at: Some(fixture.doc_overlap.created_at.clone()),
        },
    ];
    expected_overlap_context_backlinks.sort_by(|a, b| {
        a.source_id
            .cmp(&b.source_id)
            .then_with(|| a.target_id.cmp(&b.target_id))
            .then_with(|| a.passage.cmp(&b.passage))
    });
    let actual_overlap_context_backlinks: Vec<ExpectedContextLink> = fixture
        .workspace
        .context_backlinks(&fixture.doc_overlap.id, 50, 0)
        .unwrap()
        .iter()
        .map(ExpectedContextLink::from)
        .collect();
    assert_eq!(
        actual_overlap_context_backlinks,
        expected_overlap_context_backlinks
    );

    assert_eq!(
        fixture
            .workspace
            .context_backlinks(&fixture.doc_unlinked_target.id, 50, 0)
            .unwrap()
            .iter()
            .map(ExpectedContextLink::from)
            .collect::<Vec<_>>(),
        vec![
            expected_doc_to_doc_links
                .iter()
                .find(|link| link.target_id == fixture.doc_unlinked_target.id)
                .unwrap()
                .clone()
        ]
    );

    // Ticket-target numeric reference reads remain intact.
    let forward_doc_mentions = fixture
        .workspace
        .ticket_document_mentions(&fixture.t_forward.reference, 50, 0)
        .unwrap();
    assert_eq!(forward_doc_mentions.total, 1);
    assert_eq!(
        forward_doc_mentions
            .items
            .iter()
            .map(|item| (
                item.source_id.as_str(),
                item.source_label.as_str(),
                item.source_trashed,
                item.passage.as_str()
            ))
            .collect::<Vec<_>>(),
        vec![(
            fixture.doc_mention_open.id.as_str(),
            "Mention open doc",
            false,
            "Wait for T-KQ8 before shipping."
        )]
    );

    let in_progress_doc_mentions = fixture
        .workspace
        .ticket_document_mentions(&fixture.t_in_progress.reference, 50, 0)
        .unwrap();
    assert_eq!(in_progress_doc_mentions.total, 1);
    assert_eq!(
        in_progress_doc_mentions.items[0].source_id,
        fixture.doc_unlinked_target.id
    );

    let forward_ticket_backlinks = fixture
        .workspace
        .backlinks(&fixture.t_forward.reference, 50, 0)
        .unwrap();
    assert_eq!(
        forward_ticket_backlinks
            .iter()
            .map(|link| (
                link.source_reference.as_str(),
                link.source_title.as_str(),
                link.passage.as_str()
            ))
            .collect::<Vec<_>>(),
        vec![(
            fixture.t_todo.reference.as_str(),
            "Todo ticket",
            format!(
                "Follows {} and [Act](ticketd://document/{}).",
                fixture.t_forward.reference, fixture.doc_act_unkept.id
            )
            .as_str()
        )]
    );
}
