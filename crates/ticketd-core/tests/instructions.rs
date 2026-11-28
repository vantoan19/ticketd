use ticketd_core::{Document, DocumentRole, Workspace, WriteRequest, WriteResult};

#[allow(clippy::panic)] // An unexpected write result fails the test.
fn created(result: WriteResult) -> Document {
    let WriteResult::Document(document) = result else {
        panic!("expected a Document");
    };
    document
}

#[test]
fn the_first_workflow_guide_starts_with_workspace_tags_and_is_chosen_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let ordinary = workspace.create_document(Some("Notes"), "Text").unwrap();
    workspace
        .set_document_tag(&ordinary.id, "area:billing", true)
        .unwrap();
    workspace
        .set_document_tag(&ordinary.id, "needs-design", true)
        .unwrap();

    let guide = created(
        workspace
            .write(Some("make-guide"), WriteRequest::CreateWorkflowGuide)
            .unwrap(),
    );
    assert_eq!(guide.title.as_deref(), Some("Untitled guide"));
    assert_eq!(guide.role, Some(DocumentRole::WorkflowGuide));
    assert!(guide.body.contains("## Ticket types\n"));
    assert!(
        guide
            .body
            .contains("## Tags\n\n- Tags in this Workspace: `area:billing`, `needs-design`.")
    );
    assert!(guide.body.contains("## Workflows by type\n"));
    assert!(guide.body.contains("## Reporting to ticketd\n"));
    assert_eq!(
        workspace.active_workflow_guide().unwrap(),
        Some(guide.clone())
    );
    assert_eq!(
        created(
            workspace
                .write(Some("make-guide"), WriteRequest::CreateWorkflowGuide)
                .unwrap()
        ),
        guide
    );
    assert_eq!(workspace.instructions().unwrap().guides.len(), 1);
    assert_eq!(workspace.show_document(&ordinary.id).unwrap().role, None);
}

#[test]
fn one_guide_can_be_chosen_or_cleared_and_duplication_does_not_choose_it() {
    use ticketd_core::{DocumentPatch, Error};

    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let first = created(
        workspace
            .write(None, WriteRequest::CreateWorkflowGuide)
            .unwrap(),
    );
    let first = workspace
        .change_document(
            &first.id,
            DocumentPatch {
                title: Some(Some("Everyday workflow".into())),
                body: Some("## Reporting\n\nLeave an update.".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let copy = || WriteRequest::DuplicateWorkflowGuide {
        id: first.id.clone(),
    };
    let second = created(workspace.write(Some("duplicate"), copy()).unwrap());
    assert_eq!(
        created(workspace.write(Some("duplicate"), copy()).unwrap()),
        second
    );
    assert_ne!(first.id, second.id);
    assert_eq!(second.heading, "Everyday workflow copy");
    assert_eq!(second.body, first.body);
    assert_eq!(second.role, Some(DocumentRole::WorkflowGuide));
    assert_eq!(
        workspace.active_workflow_guide().unwrap(),
        Some(first.clone())
    );

    let choose = || WriteRequest::ChooseWorkflowGuide {
        id: Some(second.id.clone()),
    };
    assert_eq!(
        workspace.write(Some("switch"), choose()).unwrap(),
        WriteResult::WorkflowGuideChosen(Some(second.id.clone()))
    );
    assert_eq!(
        workspace.active_workflow_guide().unwrap(),
        Some(second.clone())
    );
    let token = workspace.change_token().unwrap();
    workspace
        .write(None, WriteRequest::ChooseWorkflowGuide { id: None })
        .unwrap();
    assert!(workspace.change_token().unwrap() > token);
    assert_eq!(workspace.active_workflow_guide().unwrap(), None);
    workspace.write(Some("switch"), choose()).unwrap();
    assert_eq!(workspace.active_workflow_guide().unwrap(), None);
    workspace
        .write(None, WriteRequest::CreateWorkflowGuide)
        .unwrap();
    assert_eq!(workspace.active_workflow_guide().unwrap(), None);

    let ordinary = workspace.create_document(Some("Notes"), "").unwrap();
    assert!(matches!(
        workspace.write(
            None,
            WriteRequest::ChooseWorkflowGuide {
                id: Some(ordinary.id)
            }
        ),
        Err(Error::NotWorkflowGuide(_))
    ));
}

#[test]
fn stopping_one_guide_does_not_clear_an_intervening_choice() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let first = created(
        workspace
            .write(None, WriteRequest::CreateWorkflowGuide)
            .unwrap(),
    );
    let second = created(
        workspace
            .write(None, WriteRequest::CreateWorkflowGuide)
            .unwrap(),
    );
    let stop_first = || WriteRequest::StopWorkflowGuide {
        id: first.id.clone(),
    };
    let choose = |id: &str| WriteRequest::ChooseWorkflowGuide {
        id: Some(id.to_owned()),
    };

    workspace.write(None, choose(&second.id)).unwrap();
    workspace.write(Some("stop-first"), stop_first()).unwrap();
    assert_eq!(workspace.active_workflow_guide().unwrap(), Some(second));

    workspace.write(None, choose(&first.id)).unwrap();
    workspace.write(Some("stop-first"), stop_first()).unwrap();
    assert_eq!(
        workspace.active_workflow_guide().unwrap(),
        Some(first.clone())
    );
    workspace
        .write(Some("new-stop-request"), stop_first())
        .unwrap();
    assert!(workspace.active_workflow_guide().unwrap().is_none());
}

#[test]
fn document_rows_name_the_chosen_guide_in_each_read() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let first = created(
        workspace
            .write(None, WriteRequest::CreateWorkflowGuide)
            .unwrap(),
    );
    let second = created(
        workspace
            .write(None, WriteRequest::CreateWorkflowGuide)
            .unwrap(),
    );

    for expected in [&first.id, &second.id] {
        workspace
            .write(
                None,
                WriteRequest::ChooseWorkflowGuide {
                    id: Some(expected.clone()),
                },
            )
            .unwrap();
        let current = workspace.current_work(false).unwrap();
        assert_eq!(
            current
                .instructions
                .iter()
                .filter(|row| row.active_workflow_guide)
                .map(|row| &row.id)
                .collect::<Vec<_>>(),
            vec![expected],
        );
        assert!(
            workspace
                .document_row(expected)
                .unwrap()
                .active_workflow_guide
        );
    }
}

#[test]
fn trash_remembers_the_chosen_guide_and_restore_leaves_it_unchosen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let guide = created(
        workspace
            .write(None, WriteRequest::CreateWorkflowGuide)
            .unwrap(),
    );
    let next = created(
        workspace
            .write(None, WriteRequest::CreateWorkflowGuide)
            .unwrap(),
    );

    workspace.set_document_trashed(&next.id, true).unwrap();
    let before = workspace.instructions().unwrap();
    assert_eq!(before.active_guide_id.as_deref(), Some(guide.id.as_str()));
    assert!(before.trashed_guide.is_none());

    let request = || WriteRequest::TrashDocument {
        id: guide.id.clone(),
    };
    workspace.write(Some("trash"), request()).unwrap();
    drop(workspace);
    let mut workspace = Workspace::open(&path).unwrap();
    let trashed = workspace.instructions().unwrap();
    assert!(trashed.active_guide_id.is_none());
    assert_eq!(trashed.trashed_guide.unwrap().id, guide.id);
    assert!(trashed.guides.is_empty());
    assert_eq!(workspace.active_workflow_guide().unwrap(), None);

    workspace
        .write(
            None,
            WriteRequest::RestoreDocument {
                id: guide.id.clone(),
            },
        )
        .unwrap();
    assert!(workspace.instructions().unwrap().trashed_guide.is_none());
    assert_eq!(workspace.active_workflow_guide().unwrap(), None);
    assert!(created(workspace.write(Some("trash"), request()).unwrap()).trashed);
    assert!(!workspace.show_document(&guide.id).unwrap().trashed);
}

#[test]
fn all_six_topics_have_fixed_titles_and_starters_and_outlive_guide_choices() {
    use ticketd_core::{DocumentPatch, Error, InstructionTopic};

    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let cases = [
        (
            InstructionTopic::Tickets,
            "Instructions for tickets",
            "Titles say what is wrong or what to build, not how.",
        ),
        (
            InstructionTopic::Updates,
            "Instructions for updates",
            "Post one when you start, find the cause, change direction, get stuck or hand off.",
        ),
        (
            InstructionTopic::Documents,
            "Instructions for Documents",
            "Start with a one-line summary.",
        ),
        (
            InstructionTopic::Files,
            "Instructions for files",
            "Attach before and after screenshots for UI changes.",
        ),
        (
            InstructionTopic::Evidence,
            "Instructions for evidence",
            "Record the branch and the pull request.",
        ),
        (
            InstructionTopic::Plans,
            "Instructions for Plans",
            "One Plan per feature, with its spec as a Document.",
        ),
    ];
    for (topic, title, first_line) in cases {
        let request = || WriteRequest::CreateTopicInstructions { topic };
        let document = created(workspace.write(None, request()).unwrap());
        assert_eq!(document.role, Some(DocumentRole::Instructions(topic)));
        assert_eq!(document.title.as_deref(), Some(title));
        let lines: Vec<_> = document.body.lines().collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], format!("- {first_line}"));
        assert!(lines.iter().all(|line| line.starts_with("- ")));
        assert_eq!(
            workspace.topic_instructions(topic).unwrap(),
            Some(document.clone())
        );
        assert_eq!(created(workspace.write(None, request()).unwrap()), document);
        let row = workspace.instructions().unwrap().topics.pop().unwrap();
        assert_eq!(row.first_line, first_line);
        assert_eq!(row.document.role, Some(DocumentRole::Instructions(topic)));
        assert!(!row.trashed);
    }

    let guide = created(
        workspace
            .write(None, WriteRequest::CreateWorkflowGuide)
            .unwrap(),
    );
    workspace
        .write(
            None,
            WriteRequest::ChooseWorkflowGuide { id: Some(guide.id) },
        )
        .unwrap();
    workspace
        .write(None, WriteRequest::ChooseWorkflowGuide { id: None })
        .unwrap();
    assert_eq!(
        workspace.instruction_topics().unwrap(),
        InstructionTopic::ALL
    );

    let topic = InstructionTopic::Tickets;
    let document = workspace.topic_instructions(topic).unwrap().unwrap();
    assert!(matches!(
        workspace.change_document(
            &document.id,
            DocumentPatch {
                title: Some(None),
                ..Default::default()
            }
        ),
        Err(Error::FixedInstructionsTitle)
    ));
    workspace.set_document_trashed(&document.id, true).unwrap();
    assert!(workspace.topic_instructions(topic).unwrap().is_none());
    assert!(!workspace.instruction_topics().unwrap().contains(&topic));
    assert!(workspace.instructions().unwrap().topics[0].trashed);
    assert!(matches!(
        workspace.write(None, WriteRequest::CreateTopicInstructions { topic }),
        Err(Error::DocumentTrashed(_))
    ));
    workspace.set_document_trashed(&document.id, false).unwrap();
    assert_eq!(workspace.topic_instructions(topic).unwrap(), Some(document));
}

#[test]
fn applying_synced_trash_clears_the_guide_and_moves_the_change_token() {
    use ticketd_core::{SyncKind, SyncValue};

    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let guide = created(
        workspace
            .write(None, WriteRequest::CreateWorkflowGuide)
            .unwrap(),
    );
    let mut record = workspace
        .export_sync_record(SyncKind::Document, &guide.id)
        .unwrap();
    record
        .fields
        .insert("trashed".into(), SyncValue::Flag(true));

    let token = workspace.change_token().unwrap();
    workspace.apply_sync_record(&record).unwrap();
    assert!(workspace.change_token().unwrap() > token);
    let instructions = workspace.instructions().unwrap();
    assert_eq!(instructions.active_guide_id, None);
    assert_eq!(instructions.trashed_guide.unwrap().id, guide.id);
    let export = workspace.export().unwrap();
    assert_eq!(export["documents"][0]["role"], "workflow_guide");
    assert_eq!(
        export["workspace_instructions"][0]["active_guide_id"],
        serde_json::Value::Null
    );
    assert_eq!(
        export["workspace_instructions"][0]["trashed_guide_id"],
        guide.id
    );

    record
        .fields
        .insert("trashed".into(), SyncValue::Flag(false));
    workspace.apply_sync_record(&record).unwrap();
    assert!(workspace.instructions().unwrap().trashed_guide.is_none());
    assert!(workspace.active_workflow_guide().unwrap().is_none());
}

#[test]
fn undo_restores_the_guides_and_only_reselects_the_guide_that_was_active_at_trash() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let active = created(
        workspace
            .write(None, WriteRequest::CreateWorkflowGuide)
            .unwrap(),
    );
    let inactive = created(
        workspace
            .write(None, WriteRequest::CreateWorkflowGuide)
            .unwrap(),
    );

    for (guide, was_active) in [(&inactive, false), (&active, true)] {
        let trash = || WriteRequest::TrashWorkflowGuide {
            id: guide.id.clone(),
        };
        let undo = || WriteRequest::UndoTrashWorkflowGuide {
            id: guide.id.clone(),
            was_active,
        };
        let trash_id = format!("trash-{}", guide.id);
        let undo_id = format!("undo-{}", guide.id);
        let trashed = workspace.write(Some(&trash_id), trash()).unwrap();
        assert_eq!(trashed, WriteResult::WorkflowGuideTrashed { was_active });
        assert!(workspace.show_document(&guide.id).unwrap().trashed);
        assert_eq!(
            workspace.instructions().unwrap().active_guide_id,
            (!was_active).then(|| active.id.clone())
        );

        let restored = workspace.write(Some(&undo_id), undo()).unwrap();
        assert_eq!(restored, WriteResult::Document(guide.clone()));
        assert_eq!(
            workspace.active_workflow_guide().unwrap().unwrap().id,
            active.id
        );

        // Replaying either write returns its saved result without reapplying it.
        assert_eq!(workspace.write(Some(&trash_id), trash()).unwrap(), trashed);
        assert!(!workspace.show_document(&guide.id).unwrap().trashed);
        workspace
            .write(
                None,
                WriteRequest::ChooseWorkflowGuide {
                    id: Some(inactive.id.clone()),
                },
            )
            .unwrap();
        assert_eq!(workspace.write(Some(&undo_id), undo()).unwrap(), restored);
        assert_eq!(
            workspace.active_workflow_guide().unwrap().unwrap().id,
            inactive.id
        );
        workspace
            .write(
                None,
                WriteRequest::ChooseWorkflowGuide {
                    id: Some(active.id.clone()),
                },
            )
            .unwrap();
    }
}
