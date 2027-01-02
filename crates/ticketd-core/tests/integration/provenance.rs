use ticketd_core::sync::{AttachmentDownload, MIN_POLL_INTERVAL_SECS};
use ticketd_core::{
    ActivityFeedEntry, ActivityPatch, ChatObservation, ChatSubmissionIntent, EvidenceInput,
    EvidenceKind, NewChat, OriginChannel, Status, TicketPatch, TicketWorkAction, Workspace,
};

#[test]
fn activity_and_evidence_keep_their_original_author_location_and_source() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    workspace
        .set_sync_settings(
            "Studio Mac",
            MIN_POLL_INTERVAL_SECS,
            AttachmentDownload::Automatic,
        )
        .unwrap();
    let ticket = workspace
        .create_ticket("Check the sign-in failure")
        .unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".to_owned(),
                execution_folder: dir
                    .path()
                    .join("sign-in-timeout")
                    .to_str()
                    .unwrap()
                    .to_owned(),
                folder_managed: false,
                links: vec![],
            },
        )
        .unwrap();
    workspace.act_for_chat(&chat.id).unwrap();

    let report = workspace
        .add_activity_with_details(&ticket.reference, "Fixed sign-in", None, None, None)
        .unwrap();
    let origin = report.origin.as_ref().unwrap();
    assert_eq!(origin.actor.as_deref(), Some("codex"));
    assert_eq!(origin.device_label.as_deref(), Some("Studio Mac"));
    assert_eq!(origin.checkout_label.as_deref(), Some("sign-in-timeout"));
    assert_eq!(origin.channel, Some(OriginChannel::CommandLine));
    assert_eq!(origin.created_at, report.reported_at);
    assert!(uuid::Uuid::parse_str(&origin.id).is_ok());

    let evidence = workspace
        .add_evidence(
            &ticket.reference,
            EvidenceInput {
                kind: EvidenceKind::PullRequest,
                name: "Sign-in recovery".into(),
                value: "https://github.com/example/app/pull/57".into(),
                editing_agent: None,
            },
        )
        .unwrap();
    assert_eq!(
        evidence.origin.as_ref().unwrap().source_label.as_deref(),
        Some("GitHub")
    );
    workspace
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                status: Some(Status::InReview),
                editing_agent: Some("Codex".into()),
                ..Default::default()
            },
        )
        .unwrap();

    workspace
        .set_sync_settings(
            "Travel Mac",
            MIN_POLL_INTERVAL_SECS,
            AttachmentDownload::Automatic,
        )
        .unwrap();
    workspace
        .set_chat_execution_folder(&chat.id, "/new/checkout", false)
        .unwrap();
    workspace
        .edit_activity(
            &ticket.reference,
            &report.id,
            ActivityPatch {
                brief: Some("Fixed sign-in and added checks".into()),
                editing_agent: Some("Later editor".into()),
            },
        )
        .unwrap();
    let linked = workspace
        .evidence_view_page(&ticket.reference, 10, 0)
        .unwrap();
    assert_eq!(linked.pull_requests[0].evidence[0].origin, evidence.origin);
    assert_eq!(linked.proof[0].origin, evidence.origin);

    workspace
        .edit_evidence(
            &ticket.reference,
            &evidence.id,
            EvidenceInput {
                kind: EvidenceKind::PullRequest,
                name: "Sign-in recovery".into(),
                value: "https://git.example.com/org/app/pull/57".into(),
                editing_agent: Some("Later editor".into()),
            },
        )
        .unwrap();
    let current = workspace.activity(&ticket.reference, &report.id).unwrap();
    assert_eq!(current.editing_agent.as_deref(), Some("Later editor"));
    assert_eq!(current.origin, report.origin);
    assert_eq!(
        workspace
            .latest_update(&ticket.reference)
            .unwrap()
            .unwrap()
            .origin,
        report.origin
    );
    let proof = workspace.evidence_page(&ticket.reference, 10, 0).unwrap();
    assert_eq!(proof.items[0].origin, evidence.origin);
    assert_eq!(proof.proof[0].origin, evidence.origin);
    let history = workspace.ticket_history(&ticket.reference).unwrap();
    let event = history.iter().find(|event| event.kind == "status").unwrap();
    let status = event.origin.as_ref().unwrap();
    assert_eq!(status.created_at, event.timestamp);
    assert_eq!(status.actor.as_deref(), Some("Codex"));
    assert_eq!(status.device_label.as_deref(), Some("Studio Mac"));
    let feed = workspace.activity_feed(&ticket.reference, 20, 0).unwrap();
    assert!(feed.iter().any(|entry| matches!(
        entry, ActivityFeedEntry::Authored { activity } if activity.origin == report.origin
    )));
    assert!(feed.iter().any(|entry| matches!(
        entry, ActivityFeedEntry::Automatic { event: item, .. } if item.origin.as_ref() == Some(status)
    )));
    let portable = workspace.export().unwrap()["record_origins"].to_string();
    assert!(!portable.contains(dir.path().to_str().unwrap()));
    assert!(!portable.contains(&chat.id));
    assert!(!portable.contains("/new/checkout"));
}

#[test]
fn linked_files_and_documents_preserve_source_and_the_independent_link_actions() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    workspace.act_as_local_person().unwrap();
    workspace
        .set_sync_settings(
            "Author’s desktop",
            MIN_POLL_INTERVAL_SECS,
            AttachmentDownload::Automatic,
        )
        .unwrap();
    let first = workspace.create_ticket("Original").unwrap();
    let second = workspace.create_ticket("Reuse").unwrap();
    let document = workspace
        .create_document(Some("Test notes"), "Notes")
        .unwrap();
    let file = workspace
        .import_attachment_bytes("snapshot", "trace.txt", b"trace", |_, _| true)
        .unwrap();
    workspace
        .set_ticket_attachment(&first.reference, &file.id, true)
        .unwrap();
    workspace
        .set_ticket_document(&first.reference, &document.id, true)
        .unwrap();
    let first_file = workspace.ticket_files(&first.reference).unwrap().remove(0);
    let first_document = workspace
        .context_links(&first.reference, 10, 0)
        .unwrap()
        .remove(0);

    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".to_owned(),
                execution_folder: "/work/other-checkout".to_owned(),
                folder_managed: false,
                links: vec![],
            },
        )
        .unwrap();
    workspace.act_for_chat(&chat.id).unwrap();
    workspace
        .set_sync_settings(
            "Linker’s desktop",
            MIN_POLL_INTERVAL_SECS,
            AttachmentDownload::Automatic,
        )
        .unwrap();
    for _ in 0..2 {
        workspace
            .set_ticket_attachment(&second.reference, &file.id, true)
            .unwrap();
        workspace
            .set_ticket_document(&second.reference, &document.id, true)
            .unwrap();
    }

    let second_file = workspace.ticket_files(&second.reference).unwrap().remove(0);
    let second_document = workspace
        .context_links(&second.reference, 10, 0)
        .unwrap()
        .remove(0);
    assert_eq!(second_file.origin, first_file.origin);
    assert_eq!(second_document.origin, first_document.origin);
    assert_eq!(
        second_file.origin.as_ref().unwrap().device_label.as_deref(),
        Some("Author’s desktop")
    );
    assert_eq!(
        second_document.origin.as_ref().unwrap().channel,
        Some(OriginChannel::Desktop)
    );
    assert_eq!(
        second_file.link_origin.as_ref().unwrap().actor.as_deref(),
        Some("codex")
    );
    assert_eq!(
        second_document
            .link_origin
            .as_ref()
            .unwrap()
            .actor
            .as_deref(),
        Some("codex")
    );
    assert_ne!(first_file.link_origin, second_file.link_origin);
    assert_ne!(first_document.link_origin, second_document.link_origin);
    assert_eq!(
        workspace.ticket_attachments(&second.reference).unwrap(),
        std::slice::from_ref(&file)
    );

    workspace
        .set_ticket_attachment(&second.reference, &file.id, false)
        .unwrap();
    workspace
        .set_ticket_attachment(&second.reference, &file.id, true)
        .unwrap();
    let reattached = workspace.ticket_files(&second.reference).unwrap().remove(0);
    assert_ne!(reattached.link_origin, second_file.link_origin);
    assert_eq!(reattached.origin, second_file.origin);

    let backup = dir.path().join("backup.sqlite3");
    workspace.backup(&backup).unwrap();
    let restored = dir.path().join("restored.sqlite3");
    Workspace::restore(&restored, &backup).unwrap();
    let restored = Workspace::open_existing(&restored).unwrap();
    assert_eq!(
        restored.ticket_files(&second.reference).unwrap(),
        [reattached]
    );
    assert_eq!(
        restored.context_links(&second.reference, 10, 0).unwrap()[0].link_origin,
        second_document.link_origin
    );
    let export = restored.export().unwrap();
    let facts = export["record_origins"].as_array().unwrap();
    assert_eq!(
        facts
            .iter()
            .filter(|fact| fact["kind"] == "attachment_link")
            .count(),
        3
    );
    assert_eq!(
        facts
            .iter()
            .filter(|fact| fact["kind"] == "document_link")
            .count(),
        2
    );
}

#[test]
fn an_older_edited_record_keeps_its_known_editor_without_gaining_an_origin() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    ticketd_core::create_workspace_at_format_version(&path, 119).unwrap();
    {
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection.execute(
            "INSERT INTO tickets (id, reference, title, status) VALUES ('ticket', 'T-KQ1', 'From an old workspace', 'Todo')",
            [],
        ).unwrap();
        connection.execute(
            "INSERT INTO activities (id, ticket_id, brief, reported_at, updated_at, editing_agent)
             VALUES ('activity', 'ticket', 'Earlier update', '2026-01-01T12:00:00Z', '2026-01-02T12:00:00Z', 'Known editor')",
            [],
        ).unwrap();
    }
    let workspace = Workspace::open_existing(&path).unwrap();
    let old = workspace.activity("T-KQ1", "activity").unwrap();
    assert_eq!(old.editing_agent.as_deref(), Some("Known editor"));
    assert_eq!(old.reported_at, "2026-01-01T12:00:00Z");
    assert_eq!(old.updated_at, "2026-01-02T12:00:00Z");
    assert!(old.origin.is_none());
}

#[test]
fn a_tracked_attempt_keeps_the_origin_of_its_first_activity() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    workspace
        .set_sync_settings(
            "Studio Mac",
            MIN_POLL_INTERVAL_SECS,
            AttachmentDownload::Automatic,
        )
        .unwrap();
    let ticket = workspace.create_ticket("Follow the work").unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: dir
                    .path()
                    .join("first-checkout")
                    .to_str()
                    .unwrap()
                    .to_owned(),
                folder_managed: false,
                links: vec![],
            },
        )
        .unwrap();
    let input = workspace
        .save_chat_input(None, &chat.id, "Follow the work")
        .unwrap();
    workspace
        .record_chat_submission(
            &chat.id,
            &input.id,
            "first-send",
            ChatSubmissionIntent::NewTurn,
        )
        .unwrap();
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                ChatObservation::SubmissionAcknowledged {
                    attempt_id: "first-send".into(),
                },
                ChatObservation::TurnStarted {
                    turn_id: "first-turn".into(),
                    native_turn_id: None,
                    origin: None,
                    harness: None,
                    native_session_id: None,
                },
                ChatObservation::SubmissionProcessing {
                    attempt_id: "first-send".into(),
                    turn_id: "first-turn".into(),
                },
            ],
        )
        .unwrap();
    workspace.act_for_chat(&chat.id).unwrap();
    let started = workspace
        .record_ticket_work(
            &ticket.reference,
            TicketWorkAction::Start,
            "Find the failure",
            Some("start-work"),
        )
        .unwrap();

    workspace
        .set_chat_execution_folder(&chat.id, "/new/checkout", false)
        .unwrap();
    workspace
        .set_sync_settings(
            "Travel Mac",
            MIN_POLL_INTERVAL_SECS,
            AttachmentDownload::Automatic,
        )
        .unwrap();
    let attempt = workspace
        .ticket_work_attempts(&ticket.reference)
        .unwrap()
        .remove(0);
    let origin = attempt.origin.as_ref().unwrap();
    assert_eq!(origin.device_label.as_deref(), Some("Studio Mac"));
    assert_eq!(origin.checkout_label.as_deref(), Some("first-checkout"));
    assert_eq!(origin.created_at, attempt.started_at);
    assert_eq!(attempt.origin, started.activity.origin);
    let replay = workspace
        .record_ticket_work(
            &ticket.reference,
            TicketWorkAction::Start,
            "Find the failure",
            Some("start-work"),
        )
        .unwrap();
    assert_eq!(replay, started);

    let export = workspace.export().unwrap();
    let exported_origin = export["record_origins"]
        .as_array()
        .unwrap()
        .iter()
        .find(|fact| fact["id"] == origin.id.as_str())
        .unwrap();
    assert_eq!(exported_origin["record_id"], started.activity.id.as_str());
    assert_eq!(exported_origin["work_action"], "start");
}
