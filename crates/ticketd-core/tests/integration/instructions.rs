#![allow(clippy::unwrap_used)] // Test setup and assertions.

use crate::support::worktree_git;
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
fn all_topics_have_fixed_titles_and_starters_and_outlive_guide_choices() {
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
        (
            InstructionTopic::Whiteboards,
            "Instructions for Whiteboards",
            "One thought per note, in a few lines.",
        ),
        (
            InstructionTopic::Today,
            "Instructions for Today",
            "Plan around the person’s priorities and available time.",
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
            project_ids: Vec::new(),
        };
        let trash_id = format!("trash-{}", guide.id);
        let undo_id = format!("undo-{}", guide.id);
        let trashed = workspace.write(Some(&trash_id), trash()).unwrap();
        assert_eq!(
            trashed,
            WriteResult::WorkflowGuideTrashed {
                was_active,
                project_ids: Vec::new(),
            }
        );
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

fn make_project(
    workspace: &mut Workspace,
    root: &std::path::Path,
    name: &str,
) -> ticketd_core::Project {
    let checkout = root.join(name);
    std::fs::create_dir_all(&checkout).unwrap();
    workspace
        .create_project(name, checkout.to_str().unwrap())
        .unwrap()
}

#[test]
fn project_workflow_guide_choices_inherit_override_clear_and_replay() {
    use ticketd_core::{
        DocumentPatch, Error, ProjectWorkflowGuideChoice, ProjectWorkflowGuideMode,
    };

    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let project = make_project(&mut workspace, dir.path(), "Alpha");
    let first = created(
        workspace
            .write(None, WriteRequest::CreateWorkflowGuide)
            .unwrap(),
    );
    let first = workspace
        .change_document(
            &first.id,
            DocumentPatch {
                title: Some(Some("Workspace default".into())),
                ..Default::default()
            },
        )
        .unwrap();
    let second = created(
        workspace
            .write(None, WriteRequest::CreateWorkflowGuide)
            .unwrap(),
    );
    let second = workspace
        .change_document(
            &second.id,
            DocumentPatch {
                title: Some(Some("Alpha guide".into())),
                ..Default::default()
            },
        )
        .unwrap();

    // Default is inherit, inheriting Workspace's active guide.
    let initial = workspace.project_instructions(&project.id).unwrap();
    assert_eq!(initial.project_id, project.id);
    assert_eq!(initial.project_name, "Alpha");
    assert!(!initial.archived);
    assert_eq!(initial.guide_mode, ProjectWorkflowGuideMode::Inherit);
    assert_eq!(initial.guide_id, None);
    assert_eq!(initial.trashed_guide, None);
    assert_eq!(
        initial.effective_guide.as_ref().map(|g| g.id.as_str()),
        Some(first.id.as_str())
    );
    assert_eq!(initial.topics.len(), 7);

    // Choosing a specific live guide overrides Workspace default, with request-id replay.
    let choose_second = || WriteRequest::ChooseProjectWorkflowGuide {
        project_id: project.id.clone(),
        choice: ProjectWorkflowGuideChoice::Guide(second.id.clone()),
    };
    let token = workspace.change_token().unwrap();
    let res = workspace
        .write(Some("proj-guide-1"), choose_second())
        .unwrap();
    assert_eq!(
        res,
        WriteResult::ProjectWorkflowGuideChosen(ProjectWorkflowGuideChoice::Guide(
            second.id.clone()
        ))
    );
    assert!(workspace.change_token().unwrap() > token);
    assert_eq!(
        workspace
            .write(Some("proj-guide-1"), choose_second())
            .unwrap(),
        res
    );
    let overridden = workspace.project_instructions(&project.id).unwrap();
    assert_eq!(overridden.guide_mode, ProjectWorkflowGuideMode::Guide);
    assert_eq!(overridden.guide_id.as_deref(), Some(second.id.as_str()));
    assert_eq!(
        overridden.effective_guide.as_ref().map(|g| g.id.as_str()),
        Some(second.id.as_str())
    );

    // Summaries list active Projects with override metadata.
    let summaries = workspace.project_instructions_summaries(false).unwrap();
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].project_id, project.id);
    assert_eq!(summaries[0].guide_mode, ProjectWorkflowGuideMode::Guide);
    assert_eq!(summaries[0].guide_id.as_deref(), Some(second.id.as_str()));
    assert_eq!(summaries[0].guide_title.as_deref(), Some("Alpha guide"));
    assert!(!summaries[0].has_trashed_guide);
    assert_eq!(summaries[0].topic_count, 0);

    // Explicit `None` suppresses Workspace's active guide.
    workspace
        .write(
            None,
            WriteRequest::ChooseProjectWorkflowGuide {
                project_id: project.id.clone(),
                choice: ProjectWorkflowGuideChoice::None,
            },
        )
        .unwrap();
    let suppressed = workspace.project_instructions(&project.id).unwrap();
    assert_eq!(suppressed.guide_mode, ProjectWorkflowGuideMode::None);
    assert_eq!(suppressed.guide_id, None);
    assert_eq!(suppressed.effective_guide, None);

    // Returning to `Inherit` restores Workspace's active guide.
    workspace
        .choose_project_workflow_guide(&project.id, &ProjectWorkflowGuideChoice::Inherit)
        .unwrap();
    let inherited = workspace.project_instructions(&project.id).unwrap();
    assert_eq!(inherited.guide_mode, ProjectWorkflowGuideMode::Inherit);
    assert_eq!(
        inherited.effective_guide.as_ref().map(|g| g.id.as_str()),
        Some(first.id.as_str())
    );

    // Rejects ordinary Documents and trashed guides.
    let ordinary = workspace.create_document(Some("Notes"), "").unwrap();
    assert!(matches!(
        workspace.choose_project_workflow_guide(
            &project.id,
            &ProjectWorkflowGuideChoice::Guide(ordinary.id)
        ),
        Err(Error::NotWorkflowGuide(_))
    ));
    workspace.set_document_trashed(&second.id, true).unwrap();
    assert!(matches!(
        workspace.choose_project_workflow_guide(
            &project.id,
            &ProjectWorkflowGuideChoice::Guide(second.id)
        ),
        Err(Error::DocumentTrashed(_))
    ));
}

#[test]
fn trashing_a_workflow_guide_clears_workspace_and_projects_and_undo_restores_all_while_plain_restore_leaves_unchosen()
 {
    use ticketd_core::{ProjectWorkflowGuideChoice, ProjectWorkflowGuideMode};

    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let guide_a = created(
        workspace
            .write(None, WriteRequest::CreateWorkflowGuide)
            .unwrap(),
    );
    let guide_b = created(
        workspace
            .write(None, WriteRequest::CreateWorkflowGuide)
            .unwrap(),
    );

    let proj_a = make_project(&mut workspace, dir.path(), "Alpha");
    let proj_b = make_project(&mut workspace, dir.path(), "Beta");
    let proj_inherit = make_project(&mut workspace, dir.path(), "Gamma");
    let proj_none = make_project(&mut workspace, dir.path(), "Delta");
    let proj_other = make_project(&mut workspace, dir.path(), "Epsilon");
    let proj_archived = make_project(&mut workspace, dir.path(), "Zeta");

    for pid in [&proj_a.id, &proj_b.id, &proj_archived.id] {
        workspace
            .choose_project_workflow_guide(
                pid,
                &ProjectWorkflowGuideChoice::Guide(guide_a.id.clone()),
            )
            .unwrap();
    }
    workspace
        .choose_project_workflow_guide(&proj_none.id, &ProjectWorkflowGuideChoice::None)
        .unwrap();
    workspace
        .choose_project_workflow_guide(
            &proj_other.id,
            &ProjectWorkflowGuideChoice::Guide(guide_b.id.clone()),
        )
        .unwrap();
    workspace
        .set_project_archived(&proj_archived.id, true)
        .unwrap();

    let mut expected_projects = vec![
        proj_a.id.clone(),
        proj_b.id.clone(),
        proj_archived.id.clone(),
    ];
    expected_projects.sort();

    // Trashing guide_a clears Workspace AND switches A, B, and archived Zeta to `none` + trashed_guide.
    let trashed = workspace
        .write(
            Some("trash-a"),
            WriteRequest::TrashWorkflowGuide {
                id: guide_a.id.clone(),
            },
        )
        .unwrap();
    assert_eq!(
        trashed,
        WriteResult::WorkflowGuideTrashed {
            was_active: true,
            project_ids: expected_projects.clone(),
        }
    );
    assert_eq!(workspace.active_workflow_guide().unwrap(), None);
    assert_eq!(
        workspace
            .instructions()
            .unwrap()
            .trashed_guide
            .as_ref()
            .map(|g| g.id.as_str()),
        Some(guide_a.id.as_str())
    );
    for pid in [&proj_a.id, &proj_b.id, &proj_archived.id] {
        let info = workspace.project_instructions(pid).unwrap();
        assert_eq!(info.guide_mode, ProjectWorkflowGuideMode::None);
        assert_eq!(info.guide_id, None);
        assert_eq!(
            info.trashed_guide.as_ref().map(|g| g.id.as_str()),
            Some(guide_a.id.as_str())
        );
    }
    // Unrelated Projects keep their choices intact.
    assert_eq!(
        workspace
            .project_instructions(&proj_inherit.id)
            .unwrap()
            .guide_mode,
        ProjectWorkflowGuideMode::Inherit
    );
    assert_eq!(
        workspace
            .project_instructions(&proj_none.id)
            .unwrap()
            .trashed_guide,
        None
    );
    assert_eq!(
        workspace
            .project_instructions(&proj_other.id)
            .unwrap()
            .guide_id
            .as_deref(),
        Some(guide_b.id.as_str())
    );

    // Immediate Undo restores guide_a and reselects it on Workspace AND A, B, and archived Zeta.
    let undone = workspace
        .write(
            Some("undo-a"),
            WriteRequest::UndoTrashWorkflowGuide {
                id: guide_a.id.clone(),
                was_active: true,
                project_ids: expected_projects.clone(),
            },
        )
        .unwrap();
    assert_eq!(undone, WriteResult::Document(guide_a.clone()));
    assert_eq!(
        workspace.active_workflow_guide().unwrap().map(|g| g.id),
        Some(guide_a.id.clone())
    );
    for pid in [&proj_a.id, &proj_b.id, &proj_archived.id] {
        let info = workspace.project_instructions(pid).unwrap();
        assert_eq!(info.guide_mode, ProjectWorkflowGuideMode::Guide);
        assert_eq!(info.guide_id.as_deref(), Some(guide_a.id.as_str()));
        assert_eq!(info.trashed_guide, None);
    }

    // Trash again, then plain Restore leaves Workspace and every affected Project unselected (`none`).
    workspace
        .write(
            None,
            WriteRequest::TrashWorkflowGuide {
                id: guide_a.id.clone(),
            },
        )
        .unwrap();
    workspace
        .write(
            None,
            WriteRequest::RestoreDocument {
                id: guide_a.id.clone(),
            },
        )
        .unwrap();
    assert_eq!(workspace.active_workflow_guide().unwrap(), None);
    assert_eq!(workspace.instructions().unwrap().trashed_guide, None);
    for pid in [&proj_a.id, &proj_b.id, &proj_archived.id] {
        let info = workspace.project_instructions(pid).unwrap();
        assert_eq!(info.guide_mode, ProjectWorkflowGuideMode::None);
        assert_eq!(info.guide_id, None);
        assert_eq!(info.trashed_guide, None);
    }
}

#[test]
#[allow(clippy::panic)] // An unexpected write result fails the test.
fn undo_workflow_guide_trash_preserves_a_newer_project_guide_choice() {
    use ticketd_core::ProjectWorkflowGuideChoice;

    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let original = created(
        workspace
            .write(None, WriteRequest::CreateWorkflowGuide)
            .unwrap(),
    );
    let replacement = created(
        workspace
            .write(None, WriteRequest::CreateWorkflowGuide)
            .unwrap(),
    );
    let project = make_project(&mut workspace, dir.path(), "Project");
    workspace
        .choose_project_workflow_guide(
            &project.id,
            &ProjectWorkflowGuideChoice::Guide(original.id.clone()),
        )
        .unwrap();
    let WriteResult::WorkflowGuideTrashed {
        was_active,
        project_ids,
    } = workspace
        .write(
            None,
            WriteRequest::TrashWorkflowGuide {
                id: original.id.clone(),
            },
        )
        .unwrap()
    else {
        panic!("expected Workflow guide Trash result");
    };
    workspace
        .choose_project_workflow_guide(
            &project.id,
            &ProjectWorkflowGuideChoice::Guide(replacement.id.clone()),
        )
        .unwrap();

    workspace
        .write(
            None,
            WriteRequest::UndoTrashWorkflowGuide {
                id: original.id.clone(),
                was_active,
                project_ids,
            },
        )
        .unwrap();

    assert!(!workspace.show_document(&original.id).unwrap().trashed);
    assert_eq!(
        workspace
            .project_instructions(&project.id)
            .unwrap()
            .guide_id,
        Some(replacement.id)
    );
}

#[test]
fn legacy_undo_trash_workflow_guide_json_without_project_ids_round_trips() {
    let legacy_request =
        r#"{"operation":"undo_trash_workflow_guide","id":"g-1","was_active":true}"#;
    let parsed: WriteRequest = serde_json::from_str(legacy_request).unwrap();
    assert_eq!(serde_json::to_string(&parsed).unwrap(), legacy_request);

    let legacy_result = r#"{"kind":"workflow_guide_trashed","value":{"was_active":true}}"#;
    let parsed_result: WriteResult = serde_json::from_str(legacy_result).unwrap();
    assert_eq!(
        parsed_result,
        WriteResult::WorkflowGuideTrashed {
            was_active: true,
            project_ids: Vec::new(),
        }
    );
    assert_eq!(
        serde_json::to_string(&parsed_result).unwrap(),
        legacy_result
    );
}

#[test]
fn project_topic_instructions_enforce_scoped_uniqueness_fixed_titles_modes_and_guarded_edits() {
    use ticketd_core::{
        DocumentInstructionProject, DocumentPatch, Error, InstructionMode, InstructionTarget,
        InstructionTopic,
    };

    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let alpha = make_project(&mut workspace, dir.path(), "Alpha");
    let beta = make_project(&mut workspace, dir.path(), "Beta");

    // Workspace topic and two different Projects' topic docs for the same topic coexist cleanly.
    let ws_tickets = created(
        workspace
            .write(
                None,
                WriteRequest::CreateTopicInstructions {
                    topic: InstructionTopic::Tickets,
                },
            )
            .unwrap(),
    );
    let alpha_create = || WriteRequest::CreateProjectTopicInstructions {
        project_id: alpha.id.clone(),
        topic: InstructionTopic::Tickets,
        body: String::new(),
        mode: InstructionMode::Append,
    };
    let alpha_tickets = created(
        workspace
            .write(Some("create-alpha-tickets"), alpha_create())
            .unwrap(),
    );
    // Request-ID replay returns the created doc rather than rejecting as duplicate.
    assert_eq!(
        created(
            workspace
                .write(Some("create-alpha-tickets"), alpha_create())
                .unwrap()
        ),
        alpha_tickets
    );
    assert_eq!(
        alpha_tickets.role,
        Some(DocumentRole::Instructions(InstructionTopic::Tickets))
    );
    assert_eq!(
        alpha_tickets.title.as_deref(),
        Some("Instructions for tickets")
    );
    assert_eq!(alpha_tickets.body, "");
    assert_eq!(alpha_tickets.project_id.as_deref(), Some(alpha.id.as_str()));
    assert_eq!(
        alpha_tickets.instruction_mode,
        Some(InstructionMode::Append)
    );

    let beta_tickets = workspace
        .create_project_topic_instructions(
            &beta.id,
            InstructionTopic::Tickets,
            "- Beta ticket rule.",
            InstructionMode::Replace,
        )
        .unwrap();
    assert_eq!(beta_tickets.project_id.as_deref(), Some(beta.id.as_str()));
    assert_eq!(
        beta_tickets.instruction_mode,
        Some(InstructionMode::Replace)
    );
    assert_eq!(
        beta_tickets.title.as_deref(),
        Some("Instructions for tickets")
    );

    // DocumentSummary carries instruction_project + instruction_mode for Project topic docs only.
    let alpha_row = workspace.document_row(&alpha_tickets.id).unwrap();
    assert_eq!(
        alpha_row.instruction_project,
        Some(DocumentInstructionProject {
            id: alpha.id.clone(),
            name: "Alpha".into(),
            archived: false,
        })
    );
    assert_eq!(alpha_row.instruction_mode, Some(InstructionMode::Append));
    let ws_row = workspace.document_row(&ws_tickets.id).unwrap();
    assert_eq!(ws_row.instruction_project, None);
    assert_eq!(ws_row.instruction_mode, None);

    // Workspace reads only see Workspace topics, never leaking Project topic docs.
    let alpha_plans = workspace
        .create_project_topic_instructions(
            &alpha.id,
            InstructionTopic::Plans,
            "- Alpha plan rule.",
            InstructionMode::Append,
        )
        .unwrap();
    assert_eq!(
        workspace.instruction_topics().unwrap(),
        vec![InstructionTopic::Tickets]
    );
    assert_eq!(
        workspace
            .topic_instructions(InstructionTopic::Plans)
            .unwrap(),
        None
    );
    assert_eq!(
        workspace.instructions().unwrap().topics.len(),
        1,
        "Workspace instructions list must exclude Project topic docs"
    );
    assert_eq!(
        workspace
            .project_topic_instructions(&alpha.id, InstructionTopic::Plans)
            .unwrap()
            .as_ref()
            .map(|d| d.id.as_str()),
        Some(alpha_plans.id.as_str())
    );

    // Duplicate creation for same (project_id, topic) rejects with existing ID (live).
    match workspace.create_project_topic_instructions(
        &alpha.id,
        InstructionTopic::Tickets,
        "Duplicate",
        InstructionMode::Append,
    ) {
        Err(Error::TopicInstructionsAlreadyExist {
            topic: InstructionTopic::Tickets,
            id,
            trashed: false,
        }) => assert_eq!(id, alpha_tickets.id),
        other => panic!("expected TopicInstructionsAlreadyExist(live), got {other:?}"),
    }

    // Fixed topic title cannot be changed.
    assert!(matches!(
        workspace.change_document(
            &alpha_tickets.id,
            DocumentPatch {
                title: Some(Some("Custom title".into())),
                ..Default::default()
            }
        ),
        Err(Error::FixedInstructionsTitle)
    ));

    // Guarded edit with revision + optional mode update.
    let read = workspace
        .read_instruction(InstructionTarget::ProjectTopic {
            project_id: &alpha.id,
            topic: InstructionTopic::Tickets,
        })
        .unwrap()
        .unwrap();
    assert_eq!(read.document.id, alpha_tickets.id);
    assert_eq!(
        read.document.instruction_mode,
        Some(InstructionMode::Append)
    );

    let edited = workspace
        .edit_instruction_with_mode(
            InstructionTarget::ProjectTopic {
                project_id: &alpha.id,
                topic: InstructionTopic::Tickets,
            },
            &alpha_tickets.id,
            &read.revision,
            "- Alpha tickets use area tags.".into(),
            Some(InstructionMode::Replace),
        )
        .unwrap();
    assert_eq!(edited.document.body, "- Alpha tickets use area tags.");
    assert_eq!(
        edited.document.instruction_mode,
        Some(InstructionMode::Replace)
    );
    assert_ne!(edited.revision, read.revision);

    // Stale revision fails with DocumentChanged.
    assert!(matches!(
        workspace.edit_instruction_with_mode(
            InstructionTarget::ProjectTopic {
                project_id: &alpha.id,
                topic: InstructionTopic::Tickets,
            },
            &alpha_tickets.id,
            &read.revision,
            "Stale".into(),
            None,
        ),
        Err(Error::DocumentChanged(_))
    ));

    // Switching mode via WriteRequest::SetProjectTopicMode updates mode and revision.
    let switched = created(
        workspace
            .write(
                Some("switch-mode"),
                WriteRequest::SetProjectTopicMode {
                    project_id: alpha.id.clone(),
                    topic: InstructionTopic::Tickets,
                    mode: InstructionMode::Append,
                    expected_document_id: None,
                },
            )
            .unwrap(),
    );
    assert_eq!(switched.instruction_mode, Some(InstructionMode::Append));
    let after_mode = workspace
        .read_instruction(InstructionTarget::ProjectTopic {
            project_id: &alpha.id,
            topic: InstructionTopic::Tickets,
        })
        .unwrap()
        .unwrap();
    assert_ne!(after_mode.revision, edited.revision);

    // Trashing keeps the (project_id, topic) slot in Trash, rejects duplicates with trashed=true,
    // exposes slot via read_project_topic_slot & project_instructions, and stops applying until restored.
    workspace
        .set_document_trashed(&alpha_tickets.id, true)
        .unwrap();
    assert_eq!(
        workspace
            .project_topic_instructions(&alpha.id, InstructionTopic::Tickets)
            .unwrap(),
        None
    );
    let slot = workspace
        .read_project_topic_slot(&alpha.id, InstructionTopic::Tickets)
        .unwrap()
        .unwrap();
    assert_eq!(slot.document.id, alpha_tickets.id);
    assert!(slot.document.trashed);
    match workspace.create_project_topic_instructions(
        &alpha.id,
        InstructionTopic::Tickets,
        "After trash",
        InstructionMode::Append,
    ) {
        Err(Error::TopicInstructionsAlreadyExist {
            topic: InstructionTopic::Tickets,
            id,
            trashed: true,
        }) => assert_eq!(id, alpha_tickets.id),
        other => panic!("expected TopicInstructionsAlreadyExist(trashed), got {other:?}"),
    }
    assert!(matches!(
        workspace.set_project_topic_mode(
            &alpha.id,
            InstructionTopic::Tickets,
            InstructionMode::Replace
        ),
        Err(Error::DocumentTrashed(_))
    ));
    let proj_info = workspace.project_instructions(&alpha.id).unwrap();
    let tickets_slot = proj_info
        .topics
        .iter()
        .find(|s| s.topic == InstructionTopic::Tickets)
        .unwrap();
    assert!(tickets_slot.trashed);
    assert!(tickets_slot.workspace_has_instructions);
    assert_eq!(
        tickets_slot.document.as_ref().map(|d| d.id.as_str()),
        Some(alpha_tickets.id.as_str())
    );
    let summary = workspace
        .project_instructions_summaries(false)
        .unwrap()
        .into_iter()
        .find(|s| s.project_id == alpha.id)
        .unwrap();
    assert_eq!(summary.topic_count, 1); // alpha_plans is live
    assert_eq!(summary.trashed_topic_count, 1); // alpha_tickets is trashed

    // Restoring makes it live again with its mode preserved.
    workspace
        .set_document_trashed(&alpha_tickets.id, false)
        .unwrap();
    let restored = workspace
        .project_topic_instructions(&alpha.id, InstructionTopic::Tickets)
        .unwrap()
        .unwrap();
    assert_eq!(restored.id, alpha_tickets.id);
    assert_eq!(restored.instruction_mode, Some(InstructionMode::Append));

    // CLI generic write refuses Project instruction variants and ChangeDocument on Project topic docs.
    for req in [
        WriteRequest::CreateProjectTopicInstructions {
            project_id: alpha.id.clone(),
            topic: InstructionTopic::Files,
            body: String::new(),
            mode: InstructionMode::Append,
        },
        WriteRequest::SetProjectTopicMode {
            project_id: alpha.id.clone(),
            topic: InstructionTopic::Tickets,
            mode: InstructionMode::Replace,
            expected_document_id: None,
        },
        WriteRequest::ChooseProjectWorkflowGuide {
            project_id: alpha.id.clone(),
            choice: ticketd_core::ProjectWorkflowGuideChoice::None,
        },
        WriteRequest::ChangeDocument {
            id: alpha_tickets.id.clone(),
            patch: DocumentPatch {
                body: Some("Bypass".into()),
                ..Default::default()
            },
        },
    ] {
        assert!(matches!(
            workspace.write_from_cli(None, req),
            Err(Error::InstructionsRequireDesktop)
        ));
    }
}

#[test]
fn effective_workflow_guide_and_topic_resolution_follow_the_precedence_matrix() {
    use ticketd_core::{
        DocumentPatch, EffectiveGuideSource, EffectiveTopicEntry, InstructionMode,
        InstructionTopic, ProjectWorkflowGuideChoice,
    };

    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let alpha = make_project(&mut workspace, dir.path(), "Alpha");
    let beta = make_project(&mut workspace, dir.path(), "Beta");

    // Effective Workflow guide without Workspace guide.
    let ws_empty = workspace.effective_workflow_guide(None).unwrap();
    assert_eq!(ws_empty.guide, None);
    assert_eq!(ws_empty.source, EffectiveGuideSource::Workspace);
    assert_eq!(ws_empty.workspace_guide_title, None);

    // Create Workspace guide G1 (auto-chosen) and Project guide G2.
    let g1 = created(
        workspace
            .write(None, WriteRequest::CreateWorkflowGuide)
            .unwrap(),
    );
    let g1 = workspace
        .change_document(
            &g1.id,
            DocumentPatch {
                title: Some(Some("Workspace guide".into())),
                ..Default::default()
            },
        )
        .unwrap();
    let g2 = created(
        workspace
            .write(None, WriteRequest::CreateWorkflowGuide)
            .unwrap(),
    );
    let g2 = workspace
        .change_document(
            &g2.id,
            DocumentPatch {
                title: Some(Some("Alpha custom guide".into())),
                ..Default::default()
            },
        )
        .unwrap();

    // Inherit resolves to Workspace guide.
    let inherited = workspace.effective_workflow_guide(Some(&alpha.id)).unwrap();
    assert_eq!(
        inherited.guide.as_ref().map(|g| g.id.as_str()),
        Some(g1.id.as_str())
    );
    assert_eq!(inherited.source, EffectiveGuideSource::Workspace);
    assert_eq!(
        inherited.workspace_guide_title.as_deref(),
        Some("Workspace guide")
    );

    // Guide override resolves to G2 with Project source.
    workspace
        .choose_project_workflow_guide(&alpha.id, &ProjectWorkflowGuideChoice::Guide(g2.id.clone()))
        .unwrap();
    let overridden = workspace.effective_workflow_guide(Some(&alpha.id)).unwrap();
    assert_eq!(
        overridden.guide.as_ref().map(|g| g.id.as_str()),
        Some(g2.id.as_str())
    );
    assert_eq!(
        overridden.source,
        EffectiveGuideSource::Project {
            project_id: alpha.id.clone(),
            project_name: "Alpha".into(),
        }
    );
    assert_eq!(
        overridden.workspace_guide_title.as_deref(),
        Some("Workspace guide")
    );

    // Explicit None resolves to no guide even though Workspace has G1.
    workspace
        .choose_project_workflow_guide(&alpha.id, &ProjectWorkflowGuideChoice::None)
        .unwrap();
    let suppressed = workspace.effective_workflow_guide(Some(&alpha.id)).unwrap();
    assert_eq!(suppressed.guide, None);
    assert_eq!(
        suppressed.source,
        EffectiveGuideSource::ProjectNone {
            project_id: alpha.id.clone(),
            project_name: "Alpha".into(),
        }
    );
    assert_eq!(
        suppressed.workspace_guide_title.as_deref(),
        Some("Workspace guide")
    );

    // 5-row topic precedence matrix:
    // Row 5: Neither live -> empty.
    let none = workspace
        .effective_topic_instructions(Some(&alpha.id), InstructionTopic::Evidence)
        .unwrap();
    assert!(none.is_empty());
    assert_eq!(none.workspace, None);
    assert_eq!(none.project, None);
    assert_eq!(none.mode, None);
    assert!(!none.replaces_workspace);

    // Row 1: Workspace live, Project absent -> Workspace doc.
    let ws_tickets = created(
        workspace
            .write(
                None,
                WriteRequest::CreateTopicInstructions {
                    topic: InstructionTopic::Tickets,
                },
            )
            .unwrap(),
    );
    let row1 = workspace
        .effective_topic_instructions(Some(&alpha.id), InstructionTopic::Tickets)
        .unwrap();
    assert_eq!(
        row1.workspace.as_ref().map(|d| d.id.as_str()),
        Some(ws_tickets.id.as_str())
    );
    assert_eq!(row1.project, None);
    assert_eq!(row1.mode, None);
    assert!(!row1.replaces_workspace);

    // Row 3: Both live + append -> Workspace followed by Project.
    let alpha_tickets = workspace
        .create_project_topic_instructions(
            &alpha.id,
            InstructionTopic::Tickets,
            "- Alpha tickets rule.",
            InstructionMode::Append,
        )
        .unwrap();
    let row3 = workspace
        .effective_topic_instructions(Some(&alpha.id), InstructionTopic::Tickets)
        .unwrap();
    assert_eq!(
        row3.workspace.as_ref().map(|d| d.id.as_str()),
        Some(ws_tickets.id.as_str())
    );
    assert_eq!(
        row3.project.as_ref().map(|d| d.id.as_str()),
        Some(alpha_tickets.id.as_str())
    );
    assert_eq!(row3.mode, Some(InstructionMode::Append));
    assert!(!row3.replaces_workspace);

    // Row 4: Both live + replace -> Project only with replaces_workspace = true.
    workspace
        .set_project_topic_mode(
            &alpha.id,
            InstructionTopic::Tickets,
            InstructionMode::Replace,
        )
        .unwrap();
    let row4 = workspace
        .effective_topic_instructions(Some(&alpha.id), InstructionTopic::Tickets)
        .unwrap();
    assert_eq!(row4.workspace, None);
    assert_eq!(
        row4.project.as_ref().map(|d| d.id.as_str()),
        Some(alpha_tickets.id.as_str())
    );
    assert_eq!(row4.mode, Some(InstructionMode::Replace));
    assert!(row4.replaces_workspace);

    // Trashing Project topic doc falls back immediately to Row 1 (Workspace doc).
    workspace
        .set_document_trashed(&alpha_tickets.id, true)
        .unwrap();
    let trashed_fallback = workspace
        .effective_topic_instructions(Some(&alpha.id), InstructionTopic::Tickets)
        .unwrap();
    assert_eq!(
        trashed_fallback.workspace.as_ref().map(|d| d.id.as_str()),
        Some(ws_tickets.id.as_str())
    );
    assert_eq!(trashed_fallback.project, None);
    assert!(!trashed_fallback.replaces_workspace);
    workspace
        .set_document_trashed(&alpha_tickets.id, false)
        .unwrap();

    // Row 2: Workspace absent (or trashed), Project live (append or replace) -> Project only, replaces_workspace = false.
    let alpha_plans = workspace
        .create_project_topic_instructions(
            &alpha.id,
            InstructionTopic::Plans,
            "- Alpha plans rule.",
            InstructionMode::Append,
        )
        .unwrap();
    let row2_append = workspace
        .effective_topic_instructions(Some(&alpha.id), InstructionTopic::Plans)
        .unwrap();
    assert_eq!(row2_append.workspace, None);
    assert_eq!(
        row2_append.project.as_ref().map(|d| d.id.as_str()),
        Some(alpha_plans.id.as_str())
    );
    assert_eq!(row2_append.mode, Some(InstructionMode::Append));
    assert!(!row2_append.replaces_workspace);

    workspace
        .set_project_topic_mode(&alpha.id, InstructionTopic::Plans, InstructionMode::Replace)
        .unwrap();
    let row2_replace = workspace
        .effective_topic_instructions(Some(&alpha.id), InstructionTopic::Plans)
        .unwrap();
    assert_eq!(row2_replace.workspace, None);
    assert_eq!(
        row2_replace.project.as_ref().map(|d| d.id.as_str()),
        Some(alpha_plans.id.as_str())
    );
    assert_eq!(row2_replace.mode, Some(InstructionMode::Replace));
    assert!(!row2_replace.replaces_workspace);

    // Trashed Workspace doc + live Project doc also resolves to Project only with replaces_workspace = false.
    workspace
        .set_document_trashed(&ws_tickets.id, true)
        .unwrap();
    let row2_ws_trashed = workspace
        .effective_topic_instructions(Some(&alpha.id), InstructionTopic::Tickets)
        .unwrap();
    assert_eq!(row2_ws_trashed.workspace, None);
    assert_eq!(
        row2_ws_trashed.project.as_ref().map(|d| d.id.as_str()),
        Some(alpha_tickets.id.as_str())
    );
    assert!(!row2_ws_trashed.replaces_workspace);
    workspace
        .set_document_trashed(&ws_tickets.id, false)
        .unwrap();

    // Effective topic listings: Workspace vs Alpha vs Beta.
    assert_eq!(
        workspace.effective_instruction_topics(None).unwrap(),
        vec![InstructionTopic::Tickets]
    );
    assert_eq!(
        workspace
            .effective_instruction_topics(Some(&alpha.id))
            .unwrap(),
        vec![InstructionTopic::Tickets, InstructionTopic::Plans]
    );
    assert_eq!(
        workspace
            .effective_instruction_topics(Some(&beta.id))
            .unwrap(),
        vec![InstructionTopic::Tickets]
    );
    assert_eq!(
        workspace.effective_topic_entries(Some(&alpha.id)).unwrap(),
        vec![
            EffectiveTopicEntry {
                topic: InstructionTopic::Tickets,
                has_workspace: true,
                project_mode: Some(InstructionMode::Replace),
            },
            EffectiveTopicEntry {
                topic: InstructionTopic::Plans,
                has_workspace: false,
                project_mode: Some(InstructionMode::Replace),
            },
        ]
    );
}

#[test]
fn archived_projects_keep_instructions_read_only_until_reactivated() {
    use ticketd_core::{
        DocumentPatch, Error, InstructionMode, InstructionTarget, InstructionTopic,
        ProjectWorkflowGuideChoice, RecordKind, TagCollection, TicketTagMove,
        TicketTagMoveDestination,
    };

    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let project = make_project(&mut workspace, dir.path(), "ArchiveMe");
    let guide = created(
        workspace
            .write(None, WriteRequest::CreateWorkflowGuide)
            .unwrap(),
    );
    workspace
        .choose_project_workflow_guide(
            &project.id,
            &ProjectWorkflowGuideChoice::Guide(guide.id.clone()),
        )
        .unwrap();
    let live_doc = workspace
        .create_project_topic_instructions(
            &project.id,
            InstructionTopic::Tickets,
            "- Initial rule.",
            InstructionMode::Append,
        )
        .unwrap();
    // Create a prior version so we can test restore_version refusal while archived.
    workspace
        .change_document(
            &live_doc.id,
            DocumentPatch {
                body: Some("- Updated rule.".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let version_id = workspace
        .versions(RecordKind::Document, &live_doc.id)
        .unwrap()[0]
        .id;
    let trashed_doc = workspace
        .create_project_topic_instructions(
            &project.id,
            InstructionTopic::Files,
            "- Trashed rule.",
            InstructionMode::Replace,
        )
        .unwrap();
    workspace
        .set_document_trashed(&trashed_doc.id, true)
        .unwrap();
    let read_before_archive = workspace
        .read_instruction(InstructionTarget::ProjectTopic {
            project_id: &project.id,
            topic: InstructionTopic::Tickets,
        })
        .unwrap()
        .unwrap();
    let group = workspace.create_ticket_tag_group("Area", &[]).unwrap();
    let group_tag = workspace
        .add_ticket_tag_to_group(&group.id, "operations")
        .unwrap();
    let change = TicketTagMove {
        destination: TicketTagMoveDestination::Scope {
            id: group.id.clone(),
            scope: [TagCollection::Documents].into_iter().collect(),
        },
        tags: vec![],
    };
    let preview = workspace.preview_ticket_tag_move(&change).unwrap();
    workspace
        .write(
            Some("scope-area-to-documents"),
            WriteRequest::ApplyTicketTagMove {
                change,
                basis: preview.basis,
                choices: vec![],
            },
        )
        .unwrap();

    workspace.set_project_archived(&project.id, true).unwrap();

    // Reads still work and preserve all settings & topic docs untouched.
    let info = workspace.project_instructions(&project.id).unwrap();
    assert!(info.archived);
    assert_eq!(info.guide_id.as_deref(), Some(guide.id.as_str()));
    assert_eq!(
        workspace
            .effective_workflow_guide(Some(&project.id))
            .unwrap()
            .guide
            .as_ref()
            .map(|g| g.id.as_str()),
        Some(guide.id.as_str())
    );
    let effective_topic = workspace
        .effective_topic_instructions(Some(&project.id), InstructionTopic::Tickets)
        .unwrap();
    assert!(effective_topic.project_archived);
    assert_eq!(
        effective_topic.project.as_ref().map(|d| d.id.as_str()),
        Some(live_doc.id.as_str())
    );
    assert!(
        workspace
            .project_instructions_summaries(false)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        workspace
            .project_instructions_summaries(true)
            .unwrap()
            .len(),
        1
    );

    // Every mutation against the archived Project's instructions is refused with ProjectArchived.
    assert!(matches!(
        workspace.choose_project_workflow_guide(&project.id, &ProjectWorkflowGuideChoice::None),
        Err(Error::ProjectArchived(_))
    ));
    assert!(matches!(
        workspace.create_project_topic_instructions(
            &project.id,
            InstructionTopic::Plans,
            "- Blocked.",
            InstructionMode::Append,
        ),
        Err(Error::ProjectArchived(_))
    ));
    assert!(matches!(
        workspace.set_project_topic_mode(
            &project.id,
            InstructionTopic::Tickets,
            InstructionMode::Replace,
        ),
        Err(Error::ProjectArchived(_))
    ));
    assert!(matches!(
        workspace.edit_instruction_with_mode(
            InstructionTarget::ProjectTopic {
                project_id: &project.id,
                topic: InstructionTopic::Tickets,
            },
            &live_doc.id,
            &read_before_archive.revision,
            "- Blocked edit.".into(),
            None,
        ),
        Err(Error::ProjectArchived(_))
    ));
    assert!(matches!(
        workspace.change_document(
            &live_doc.id,
            DocumentPatch {
                body: Some("- Blocked direct edit.".into()),
                ..Default::default()
            },
        ),
        Err(Error::ProjectArchived(_))
    ));
    assert!(matches!(
        workspace.set_document_trashed(&live_doc.id, true),
        Err(Error::ProjectArchived(_))
    ));
    assert!(matches!(
        workspace.set_document_trashed(&trashed_doc.id, false),
        Err(Error::ProjectArchived(_))
    ));
    assert!(matches!(
        workspace.restore_version(version_id),
        Err(Error::ProjectArchived(_))
    ));
    assert!(matches!(
        workspace.set_document_tag(&live_doc.id, "ops", true),
        Err(Error::ProjectArchived(_))
    ));
    assert!(matches!(
        workspace.set_document_tag_group_value(&live_doc.id, &group.id, None, Some(&group_tag.id)),
        Err(Error::ProjectArchived(_))
    ));

    // Reactivating restores full writability.
    workspace.set_project_archived(&project.id, false).unwrap();
    assert_eq!(
        workspace
            .set_document_tag_group_value(&live_doc.id, &group.id, None, Some(&group_tag.id))
            .unwrap(),
        vec![group_tag.name]
    );
    workspace
        .set_project_topic_mode(
            &project.id,
            InstructionTopic::Tickets,
            InstructionMode::Replace,
        )
        .unwrap();
    workspace
        .set_document_trashed(&trashed_doc.id, false)
        .unwrap();
    workspace
        .choose_project_workflow_guide(&project.id, &ProjectWorkflowGuideChoice::Inherit)
        .unwrap();
}

fn init_git_repo(path: &std::path::Path) {
    std::fs::create_dir_all(path).unwrap();
    worktree_git::git(path, &["init", "-b", "main"]);
    std::fs::write(path.join("README.md"), "hello\n").unwrap();
    worktree_git::git(path, &["add", "README.md"]);
    worktree_git::git(
        path,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.test",
            "commit",
            "--no-gpg-sign",
            "-m",
            "initial",
        ],
    );
}

#[test]
fn folder_resolution_covers_managed_worktrees_and_registered_checkouts_and_excludes_archived_and_removed()
 {
    use ticketd_core::{Error, NewManagedWorktree};
    use uuid::Uuid;

    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("alpha-repo");
    init_git_repo(&repo);
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let alpha = workspace
        .create_project("Alpha", repo.to_str().unwrap())
        .unwrap();

    let wt_id = Uuid::new_v4();
    let wt = workspace
        .create_managed_worktree(
            wt_id,
            &repo,
            None,
            &NewManagedWorktree {
                base_ref: "refs/heads/main".into(),
                branch: "ticketd/alpha-wt".into(),
            },
        )
        .unwrap();
    let wt_sub = wt.path.join("nested/sub");
    std::fs::create_dir_all(&wt_sub).unwrap();
    let checkout_sub = repo.join("src/mod");
    std::fs::create_dir_all(&checkout_sub).unwrap();

    // Resolves from registered checkout, nested subdir, managed worktree root, and worktree subdir.
    assert_eq!(
        workspace
            .resolve_instruction_project(&checkout_sub)
            .unwrap()
            .map(|p| p.id),
        Some(alpha.id.clone())
    );
    assert_eq!(
        workspace
            .resolve_instruction_project(&wt.path)
            .unwrap()
            .map(|p| p.id),
        Some(alpha.id.clone())
    );
    assert_eq!(
        workspace
            .resolve_instruction_project(&wt_sub)
            .unwrap()
            .map(|p| p.id),
        Some(alpha.id.clone())
    );
    assert_eq!(workspace.project_for_folder(&wt_sub).unwrap(), None);
    assert_eq!(workspace.resolve_project(&wt_sub).unwrap(), None);

    // Overlapping active checkouts return AmbiguousProject.
    let parent_repo = dir.path().join("parent");
    let child_repo = parent_repo.join("child");
    std::fs::create_dir_all(&child_repo).unwrap();
    let _parent = workspace
        .create_project("Parent", parent_repo.to_str().unwrap())
        .unwrap();
    let _child = workspace
        .create_project("Child", child_repo.to_str().unwrap())
        .unwrap();
    assert!(matches!(
        workspace.resolve_instruction_project(&child_repo),
        Err(Error::AmbiguousProject(_))
    ));

    // Archived Project is excluded from both checkout and managed worktree resolution.
    workspace.set_project_archived(&alpha.id, true).unwrap();
    assert_eq!(
        workspace
            .resolve_instruction_project(&checkout_sub)
            .unwrap(),
        None
    );
    assert_eq!(
        workspace.resolve_instruction_project(&wt.path).unwrap(),
        None
    );
    assert_eq!(
        workspace.resolve_instruction_project(&wt_sub).unwrap(),
        None
    );
    assert_eq!(workspace.project_for_folder(&wt_sub).unwrap(), None);

    // Reactivating restores worktree resolution.
    workspace.set_project_archived(&alpha.id, false).unwrap();
    assert_eq!(
        workspace
            .resolve_instruction_project(&wt.path)
            .unwrap()
            .map(|p| p.id),
        Some(alpha.id.clone())
    );

    // Removing the managed worktree excludes it even if a folder exists at that path.
    std::fs::remove_dir_all(wt.path.join("nested")).unwrap();
    let preview = workspace.preview_managed_worktree_removal(wt.id).unwrap();
    assert_eq!(preview.blocker, None);
    workspace
        .remove_managed_worktree(wt.id, preview.review.as_deref().unwrap(), true)
        .unwrap();
    std::fs::create_dir_all(&wt.path).unwrap();
    assert_eq!(
        workspace.resolve_instruction_project(&wt.path).unwrap(),
        None
    );
    assert_eq!(workspace.project_for_folder(&wt.path).unwrap(), None);
}

#[test]
fn chat_project_resolution_and_workflow_guide_freezing_follow_priority_order() {
    use ticketd_core::{
        ChatLink, ChatLinkKind, ChatSubmissionIntent, DocumentPatch, EffectiveGuideSource, NewChat,
        NewManagedWorktree, ProjectWorkflowGuideChoice,
    };
    use uuid::Uuid;

    let dir = tempfile::tempdir().unwrap();
    let alpha_repo = dir.path().join("alpha-repo");
    init_git_repo(&alpha_repo);
    let beta_repo = dir.path().join("beta-repo");
    std::fs::create_dir_all(&beta_repo).unwrap();
    let gamma_repo = dir.path().join("gamma-repo");
    std::fs::create_dir_all(&gamma_repo).unwrap();
    let scratch = dir.path().join("scratch");
    std::fs::create_dir_all(&scratch).unwrap();

    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let alpha = workspace
        .create_project("Alpha", alpha_repo.to_str().unwrap())
        .unwrap();
    let beta = workspace
        .create_project("Beta", beta_repo.to_str().unwrap())
        .unwrap();
    let gamma = workspace
        .create_project("Gamma", gamma_repo.to_str().unwrap())
        .unwrap();

    // Workspace guide G_WS (active), Alpha guide G_ALPHA, Beta explicit None, archived Gamma guide.
    let g_ws = created(
        workspace
            .write(None, WriteRequest::CreateWorkflowGuide)
            .unwrap(),
    );
    let g_ws = workspace
        .change_document(
            &g_ws.id,
            DocumentPatch {
                title: Some(Some("Workspace guide".into())),
                body: Some("Workspace guide body".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let g_alpha = created(
        workspace
            .write(None, WriteRequest::CreateWorkflowGuide)
            .unwrap(),
    );
    let g_alpha = workspace
        .change_document(
            &g_alpha.id,
            DocumentPatch {
                title: Some(Some("Alpha guide".into())),
                body: Some("Alpha guide body".into()),
                ..Default::default()
            },
        )
        .unwrap();
    workspace
        .choose_project_workflow_guide(
            &alpha.id,
            &ProjectWorkflowGuideChoice::Guide(g_alpha.id.clone()),
        )
        .unwrap();
    workspace
        .choose_project_workflow_guide(&beta.id, &ProjectWorkflowGuideChoice::None)
        .unwrap();
    workspace
        .choose_project_workflow_guide(
            &gamma.id,
            &ProjectWorkflowGuideChoice::Guide(g_alpha.id.clone()),
        )
        .unwrap();
    workspace.set_project_archived(&gamma.id, true).unwrap();

    let wt_id = Uuid::new_v4();
    let wt = workspace
        .create_managed_worktree(
            wt_id,
            &alpha_repo,
            None,
            &NewManagedWorktree {
                base_ref: "refs/heads/main".into(),
                branch: "ticketd/chat-wt".into(),
            },
        )
        .unwrap();

    let alpha_ticket = workspace
        .create_ticket_in_project("Alpha task", Some(&alpha.id))
        .unwrap();
    let beta_ticket = workspace
        .create_ticket_in_project("Beta task", Some(&beta.id))
        .unwrap();
    let trashed_beta_ticket = workspace
        .create_ticket_in_project("Trashed beta task", Some(&beta.id))
        .unwrap();
    workspace
        .set_trashed(&trashed_beta_ticket.reference, true, None)
        .unwrap();

    // 1. Managed worktree wins over conflicting linked Project/ticket.
    let wt_links = vec![ChatLink {
        kind: ChatLinkKind::Ticket,
        id: beta_ticket.id.clone(),
    }];
    assert_eq!(
        workspace
            .resolve_new_chat_project(Some(&wt.path), Some(wt.id), &wt_links)
            .unwrap()
            .map(|p| p.id),
        Some(alpha.id.clone())
    );
    let wt_preview = workspace
        .preview_chat_workflow_guide(Some(&wt.path), Some(wt.id), false, &wt_links)
        .unwrap();
    assert_eq!(
        wt_preview.effective.guide.as_ref().map(|g| g.id.as_str()),
        Some(g_alpha.id.as_str())
    );
    assert_eq!(
        wt_preview.effective.source,
        EffectiveGuideSource::Project {
            project_id: alpha.id.clone(),
            project_name: "Alpha".into(),
        }
    );

    let wt_chat = workspace
        .create_chat_for_first_message_in_worktree(
            "wt-chat-req",
            NewChat {
                title: None,
                harness: "claude-code".into(),
                execution_folder: wt.path.to_str().unwrap().into(),
                folder_managed: false,
                links: wt_links,
            },
            ticketd_core::ChatStartPicks::default(),
            "Hello from worktree",
            &[],
            wt.id,
        )
        .unwrap();
    assert_eq!(
        workspace
            .resolve_chat_project(&wt_chat.id)
            .unwrap()
            .map(|p| p.id),
        Some(alpha.id.clone())
    );
    let wt_msg = workspace
        .save_chat_input(None, &wt_chat.id, "Hello from worktree")
        .unwrap();
    workspace
        .record_chat_submission(
            &wt_chat.id,
            &wt_msg.id,
            "wt-attempt-1",
            ChatSubmissionIntent::NewTurn,
        )
        .unwrap();
    let frozen_wt = workspace.chat_workflow_guide(&wt_chat.id).unwrap().unwrap();
    assert_eq!(frozen_wt.title, "Alpha guide");
    assert_eq!(frozen_wt.markdown, "Alpha guide body");
    assert_eq!(frozen_wt.project_id.as_deref(), Some(alpha.id.as_str()));
    assert_eq!(frozen_wt.project_name.as_deref(), Some("Alpha"));
    let status_wt = workspace
        .chat_workflow_guide_status(&wt_chat.id)
        .unwrap()
        .unwrap();
    assert_eq!(status_wt.project_id.as_deref(), Some(alpha.id.as_str()));
    assert_eq!(status_wt.project_name.as_deref(), Some("Alpha"));

    // Changing Alpha's guide later NEVER alters the already-frozen Chat guide.
    workspace
        .choose_project_workflow_guide(&alpha.id, &ProjectWorkflowGuideChoice::None)
        .unwrap();
    assert_eq!(
        workspace
            .chat_workflow_guide(&wt_chat.id)
            .unwrap()
            .unwrap()
            .markdown,
        "Alpha guide body"
    );
    workspace
        .choose_project_workflow_guide(
            &alpha.id,
            &ProjectWorkflowGuideChoice::Guide(g_alpha.id.clone()),
        )
        .unwrap();

    // 2. Registered checkout with explicit Project `None` freezes absence even when Workspace has a guide.
    let beta_preview = workspace
        .preview_chat_workflow_guide(Some(&beta_repo), None, false, &[])
        .unwrap();
    assert_eq!(beta_preview.effective.guide, None);
    assert_eq!(
        beta_preview.effective.source,
        EffectiveGuideSource::ProjectNone {
            project_id: beta.id.clone(),
            project_name: "Beta".into(),
        }
    );
    assert_eq!(
        beta_preview.effective.workspace_guide_title.as_deref(),
        Some("Workspace guide")
    );
    let beta_chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "claude-code".into(),
                execution_folder: beta_repo.to_str().unwrap().into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    let beta_input = workspace
        .save_chat_input(None, &beta_chat.id, "Hello Beta")
        .unwrap();
    workspace
        .record_chat_submission(
            &beta_chat.id,
            &beta_input.id,
            "beta-attempt-1",
            ChatSubmissionIntent::NewTurn,
        )
        .unwrap();
    assert_eq!(workspace.chat_workflow_guide(&beta_chat.id).unwrap(), None);
    // Switching Beta back to Inherit later does NOT unfreeze the frozen absence.
    workspace
        .choose_project_workflow_guide(&beta.id, &ProjectWorkflowGuideChoice::Inherit)
        .unwrap();
    let beta_input2 = workspace
        .save_chat_input(None, &beta_chat.id, "Second Beta")
        .unwrap();
    workspace
        .record_chat_submission(
            &beta_chat.id,
            &beta_input2.id,
            "beta-attempt-2",
            ChatSubmissionIntent::NewTurn,
        )
        .unwrap();
    assert_eq!(workspace.chat_workflow_guide(&beta_chat.id).unwrap(), None);
    workspace
        .choose_project_workflow_guide(&beta.id, &ProjectWorkflowGuideChoice::None)
        .unwrap();

    // 3. Scratch folder + single unambiguous active linked Project (ignoring trashed ticket & archived Project).
    // Link Gamma while active, then archive it to simulate an existing link to a later-archived Project.
    workspace.set_project_archived(&gamma.id, false).unwrap();
    let single_links = vec![
        ChatLink {
            kind: ChatLinkKind::Ticket,
            id: alpha_ticket.id.clone(),
        },
        ChatLink {
            kind: ChatLinkKind::Ticket,
            id: trashed_beta_ticket.id.clone(),
        },
        ChatLink {
            kind: ChatLinkKind::Project,
            id: gamma.id.clone(),
        },
    ];
    let scratch_chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "claude-code".into(),
                execution_folder: scratch.to_str().unwrap().into(),
                folder_managed: true,
                links: single_links.clone(),
            },
        )
        .unwrap();
    workspace.set_project_archived(&gamma.id, true).unwrap();
    assert_eq!(
        workspace
            .resolve_new_chat_project(Some(&scratch), None, &single_links)
            .unwrap()
            .map(|p| p.id),
        Some(alpha.id.clone())
    );
    assert_eq!(
        workspace
            .resolve_chat_project(&scratch_chat.id)
            .unwrap()
            .map(|p| p.id),
        Some(alpha.id.clone())
    );
    let scratch_input = workspace
        .save_chat_input(None, &scratch_chat.id, "Hello scratch")
        .unwrap();
    workspace
        .record_chat_submission(
            &scratch_chat.id,
            &scratch_input.id,
            "scratch-attempt-1",
            ChatSubmissionIntent::NewTurn,
        )
        .unwrap();
    let frozen_scratch = workspace
        .chat_workflow_guide(&scratch_chat.id)
        .unwrap()
        .unwrap();
    assert_eq!(frozen_scratch.title, "Alpha guide");
    assert_eq!(
        frozen_scratch.project_id.as_deref(),
        Some(alpha.id.as_str())
    );

    // 4. Scratch folder + multiple distinct active Projects linked -> Workspace fallback.
    let multi_links = vec![
        ChatLink {
            kind: ChatLinkKind::Project,
            id: alpha.id.clone(),
        },
        ChatLink {
            kind: ChatLinkKind::Ticket,
            id: beta_ticket.id.clone(),
        },
    ];
    assert_eq!(
        workspace
            .resolve_new_chat_project(Some(&scratch), None, &multi_links)
            .unwrap(),
        None
    );
    let multi_preview = workspace
        .preview_chat_workflow_guide(Some(&scratch), None, false, &multi_links)
        .unwrap();
    assert_eq!(
        multi_preview
            .effective
            .guide
            .as_ref()
            .map(|g| g.id.as_str()),
        Some(g_ws.id.as_str())
    );
    assert_eq!(
        multi_preview.effective.source,
        EffectiveGuideSource::Workspace
    );

    // 5. Archived checkout or archived linked Project only -> Workspace fallback.
    assert_eq!(
        workspace
            .resolve_new_chat_project(Some(&gamma_repo), None, &[])
            .unwrap(),
        None
    );
    let archived_links = vec![ChatLink {
        kind: ChatLinkKind::Project,
        id: gamma.id.clone(),
    }];
    assert_eq!(
        workspace
            .resolve_new_chat_project(Some(&scratch), None, &archived_links)
            .unwrap(),
        None
    );
    let archived_chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "claude-code".into(),
                execution_folder: gamma_repo.to_str().unwrap().into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    let archived_input = workspace
        .save_chat_input(None, &archived_chat.id, "Hello archived")
        .unwrap();
    workspace
        .record_chat_submission(
            &archived_chat.id,
            &archived_input.id,
            "archived-attempt-1",
            ChatSubmissionIntent::NewTurn,
        )
        .unwrap();
    let frozen_archived = workspace
        .chat_workflow_guide(&archived_chat.id)
        .unwrap()
        .unwrap();
    assert_eq!(frozen_archived.title, "Workspace guide");
    assert_eq!(frozen_archived.project_id, None);
    assert_eq!(frozen_archived.project_name, None);

    // 6. Legacy frozen ChatWorkflowGuide JSON without project_id/project_name deserializes cleanly.
    let legacy_frozen =
        r#"{"document_id":"d-1","title":"Old guide","markdown":"Body","markdown_hash":"abc"}"#;
    let parsed_guide: ticketd_core::ChatWorkflowGuide =
        serde_json::from_str(legacy_frozen).unwrap();
    assert_eq!(parsed_guide.title, "Old guide");
    assert_eq!(parsed_guide.project_id, None);
    assert_eq!(parsed_guide.project_name, None);
    assert_eq!(serde_json::to_string(&parsed_guide).unwrap(), legacy_frozen);
}

#[test]
fn for_folder_matches_nonexistent_nested_paths_and_rejects_parent_traversal() {
    let dir = tempfile::tempdir().unwrap();
    let checkout = dir.path().join("checkout");
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(&checkout).unwrap();
    std::fs::create_dir_all(&outside).unwrap();

    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let project = workspace
        .create_project("App", checkout.to_str().unwrap())
        .unwrap();

    // A nonexistent folder inside the checkout still matches the Project.
    let nested_missing = checkout.join("scratch/nested");
    assert_eq!(
        workspace.project_for_folder(&nested_missing).unwrap(),
        Some(project.clone())
    );

    // Traversing out of the checkout via `..` from a nonexistent segment does not match.
    let escaped = checkout.join("nonexistent/../../outside");
    assert_eq!(workspace.project_for_folder(&escaped).unwrap(), None);

    #[cfg(unix)]
    {
        let symlink = dir.path().join("checkout-link");
        std::os::unix::fs::symlink(&checkout, &symlink).unwrap();
        let through_symlink = symlink.join("scratch/nested");
        assert_eq!(
            workspace.project_for_folder(&through_symlink).unwrap(),
            Some(project)
        );
    }
}

#[test]
fn archived_project_topic_document_cannot_be_pinned_or_unpinned() {
    use ticketd_core::{Error, InstructionMode, InstructionTopic};

    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let project = workspace
        .create_project("Legacy", repo.to_str().unwrap())
        .unwrap();
    let doc = workspace
        .create_project_topic_instructions(
            &project.id,
            InstructionTopic::Tickets,
            "Legacy rules",
            InstructionMode::Append,
        )
        .unwrap();

    // Archiving blocks pinning an unpinned Project topic Document.
    workspace.set_project_archived(&project.id, true).unwrap();
    assert!(matches!(
        workspace.set_document_pin(&doc.id, true),
        Err(Error::ProjectArchived(_))
    ));

    // Reactivating allows pinning; archiving again blocks unpinning.
    workspace.set_project_archived(&project.id, false).unwrap();
    workspace.set_document_pin(&doc.id, true).unwrap();
    workspace.set_project_archived(&project.id, true).unwrap();
    assert!(matches!(
        workspace.set_document_pin(&doc.id, false),
        Err(Error::ProjectArchived(_))
    ));
}
