//! Input the core refuses or normalizes the same way whichever entry point sent it:
//! checkout folders, request IDs, tag changes and editing agent names.

use std::time::Duration;

use ticketd_core::{BatchOperation, Error, TicketChange, TicketPatch, Workspace, WriteRequest};

#[allow(clippy::unwrap_used)] // Setup that fails fails the test.
fn open() -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    (dir, workspace)
}

/// A new folder in `dir`, as the canonical path text a Project stores.
#[allow(clippy::unwrap_used)] // Setup that fails fails the test.
fn folder(dir: &tempfile::TempDir, name: &str) -> String {
    let path = dir.path().join(name);
    std::fs::create_dir_all(&path).unwrap();
    let canonical = path.canonicalize().unwrap().to_str().unwrap().to_owned();
    #[cfg(windows)]
    if let Some(ordinary) = canonical.strip_prefix(r"\\?\") {
        return ordinary.to_owned();
    }
    canonical
}

#[test]
#[allow(clippy::unwrap_used)]
fn unregistering_a_checkout_keeps_the_primary_path_one_of_the_registered_paths() {
    let (dir, mut workspace) = open();
    let (first, second) = (folder(&dir, "first"), folder(&dir, "second"));
    let project = workspace.create_project("P", &first).unwrap();
    workspace.register_checkout(&project.id, &second).unwrap();

    let moved = workspace.remove_checkout(&project.id, &first).unwrap();
    assert_eq!(
        (moved.path.as_str(), moved.paths),
        (second.as_str(), vec![second.clone()])
    );

    let empty = workspace.remove_checkout(&project.id, &second).unwrap();
    assert_eq!((empty.path.as_str(), empty.paths.len()), ("", 0));

    // Naming the folder again registers it, as a rename that sends the old path does.
    let again = workspace.edit_project(&project.id, "P", &first).unwrap();
    assert_eq!((again.path, again.paths), (first.clone(), vec![first]));
}

#[test]
#[allow(clippy::unwrap_used)]
fn a_project_checkout_is_an_existing_folder_stored_as_an_absolute_path() {
    let (dir, mut workspace) = open();
    let real = folder(&dir, "real");
    let file = dir.path().join("file.txt");
    std::fs::write(&file, "not a folder").unwrap();
    let missing = dir.path().join("missing");
    let project = workspace.create_project("P", &real).unwrap();

    for refused in [
        missing.to_str().unwrap(),
        file.to_str().unwrap(),
        "./relative",
    ] {
        assert!(
            matches!(
                workspace.create_project("Q", refused),
                Err(Error::NoCheckoutFolder(_))
            ),
            "create {refused}"
        );
        assert!(
            matches!(
                workspace.edit_project(&project.id, "P", refused),
                Err(Error::NoCheckoutFolder(_))
            ),
            "edit {refused}"
        );
    }
    assert_eq!(workspace.list_projects().unwrap().len(), 1);

    // A path that reaches the folder another way is stored as the folder's own path.
    // Built from the temp path rather than `real` so indirect `..` resolution is
    // still exercised even if a workspace holds a legacy Windows verbatim path.
    let indirect = dir.path().join("real").join("..").join("real");
    let indirect = indirect.to_str().unwrap();
    assert_eq!(
        workspace
            .edit_project(&project.id, "P", indirect)
            .unwrap()
            .path,
        real
    );

    // Renaming a Project whose folder has since gone still works.
    std::fs::remove_dir(&real).unwrap();
    let renamed = workspace
        .edit_project(&project.id, "Renamed", &real)
        .unwrap();
    assert_eq!((renamed.name.as_str(), renamed.path), ("Renamed", real));
}

#[cfg(windows)]
#[test]
#[allow(clippy::unwrap_used)]
fn windows_projects_strip_verbatim_prefix_and_keep_existing_verbatim_rows_working() {
    let (dir, mut workspace) = open();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let project = workspace
        .create_project("Win", repo.to_str().unwrap())
        .unwrap();
    assert!(!project.path.starts_with(r"\\?\"), "{project:?}");
    assert_eq!(project.paths, vec![project.path.clone()]);

    // Simulate a pre-existing workspace row storing the `\\?\` verbatim form.
    let verbatim = format!(r"\\?\{}", project.path);
    drop(workspace);
    let db = dir.path().join("workspace.sqlite3");
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute(
        "UPDATE projects SET path = ?1 WHERE id = ?2",
        rusqlite::params![verbatim, project.id],
    )
    .unwrap();
    conn.execute(
        "UPDATE project_checkouts SET path = ?1 WHERE project_id = ?2",
        rusqlite::params![verbatim, project.id],
    )
    .unwrap();
    drop(conn);

    let mut workspace = Workspace::open(&db).unwrap();
    assert_eq!(
        workspace.resolve_project(&repo).unwrap().unwrap().id,
        project.id
    );
    assert_eq!(
        workspace.project_for_folder(&repo).unwrap().unwrap().id,
        project.id
    );

    // Another Project cannot take the ordinary form while the first still holds the verbatim one.
    let other_dir = dir.path().join("other");
    std::fs::create_dir_all(&other_dir).unwrap();
    let other = workspace
        .create_project("Other", other_dir.to_str().unwrap())
        .unwrap();
    assert!(matches!(
        workspace.register_checkout(&other.id, repo.to_str().unwrap()),
        Err(Error::CheckoutTaken(_))
    ));

    // Re-registering on the owning Project collapses the verbatim entry without duplicating it.
    let reregistered = workspace
        .register_checkout(&project.id, repo.to_str().unwrap())
        .unwrap();
    assert_eq!(reregistered.paths, vec![project.path.clone()]);
    assert_eq!(reregistered.path, project.path);

    let renamed = workspace
        .edit_project(&project.id, "WinRenamed", repo.to_str().unwrap())
        .unwrap();
    assert_eq!(renamed.name, "WinRenamed");
    assert_eq!(renamed.paths, vec![project.path.clone()]);
    assert_eq!(renamed.path, project.path);

    // Switching primary to an existing verbatim secondary checkout collapses the verbatim row.
    let second_dir = dir.path().join("second");
    std::fs::create_dir_all(&second_dir).unwrap();
    let second_registered = workspace
        .register_checkout(&project.id, second_dir.to_str().unwrap())
        .unwrap();
    let second_ordinary = second_registered
        .paths
        .iter()
        .find(|p| **p != project.path)
        .unwrap()
        .clone();
    let second_verbatim = format!(r"\\?\{second_ordinary}");
    drop(workspace);
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute(
        "UPDATE project_checkouts SET path = ?1 WHERE project_id = ?2 AND path = ?3",
        rusqlite::params![second_verbatim, project.id, second_ordinary],
    )
    .unwrap();
    drop(conn);
    let mut workspace = Workspace::open(&db).unwrap();
    let switched = workspace
        .edit_project(&project.id, "WinRenamed", second_dir.to_str().unwrap())
        .unwrap();
    assert_eq!(switched.path, second_ordinary);
    assert_eq!(switched.paths, vec![second_ordinary]);

    let removed = workspace
        .remove_checkout(&project.id, &second_verbatim)
        .unwrap();
    assert!(removed.paths.is_empty());
    assert!(removed.path.is_empty());
}

#[test]
#[allow(clippy::unwrap_used)]
fn a_blank_request_id_is_refused_instead_of_keying_the_write() {
    let (_dir, mut workspace) = open();
    let create = |title: &str| WriteRequest::CreateTicket {
        title: title.into(),
        project_id: None,
    };
    for blank in ["", "   "] {
        assert!(matches!(
            workspace.write(Some(blank), create("W")),
            Err(Error::EmptyRequestId)
        ));
    }
    assert!(workspace.list_tickets().unwrap().is_empty());
    workspace.write(None, create("W")).unwrap();
}

#[test]
#[allow(clippy::unwrap_used)]
fn a_tag_change_is_recorded_in_history_and_moves_updated_at() {
    let (_dir, mut workspace) = open();
    let ticket = workspace.create_ticket("T").unwrap();
    let before = workspace.show_ticket(&ticket.reference).unwrap().updated_at;

    std::thread::sleep(Duration::from_millis(20));
    workspace
        .add_tag_as(&ticket.reference, " Urgent ", Some("codex"))
        .unwrap();
    workspace.add_tag(&ticket.reference, "urgent").unwrap();
    let added = workspace.show_ticket(&ticket.reference).unwrap().updated_at;
    assert!(added > before);

    std::thread::sleep(Duration::from_millis(20));
    workspace
        .remove_tag_as(&ticket.reference, "urgent", Some("codex"))
        .unwrap();
    workspace.remove_tag(&ticket.reference, "urgent").unwrap();
    assert!(workspace.show_ticket(&ticket.reference).unwrap().updated_at > added);

    let changes: Vec<_> = workspace
        .ticket_history(&ticket.reference)
        .unwrap()
        .into_iter()
        .filter(|entry| entry.kind == "tag")
        .map(|entry| (entry.from_value, entry.to_value, entry.editing_agent))
        .collect();
    assert_eq!(
        changes,
        [
            (String::new(), "urgent".into(), Some("codex".into())),
            ("urgent".into(), String::new(), Some("codex".into())),
        ]
    );
}

#[test]
#[allow(clippy::unwrap_used)]
fn an_editing_agent_is_trimmed_and_a_blank_one_is_no_attribution() {
    let (_dir, mut workspace) = open();
    let ticket = workspace.create_ticket("T").unwrap();
    let change = |status, agent: &str| TicketPatch {
        status: Some(status),
        editing_agent: Some(agent.into()),
        ..Default::default()
    };
    workspace
        .change_ticket(&ticket.reference, change(ticketd_core::Status::Done, ""))
        .unwrap();
    workspace
        .change_ticket(
            &ticket.reference,
            change(ticketd_core::Status::Todo, "  spaced  "),
        )
        .unwrap();
    let agents: Vec<_> = workspace
        .ticket_history(&ticket.reference)
        .unwrap()
        .into_iter()
        .map(|entry| entry.editing_agent)
        .collect();
    assert_eq!(agents, [None, Some("spaced".to_owned())]);
}

#[test]
#[allow(clippy::unwrap_used)]
fn an_unregistered_folder_matches_no_project_by_either_lookup() {
    let (dir, mut workspace) = open();
    let checkout = folder(&dir, "checkout");
    let project = workspace.create_project("P", &checkout).unwrap();
    let inside = std::path::Path::new(&checkout);
    assert_eq!(
        workspace.resolve_project(inside).unwrap().unwrap().id,
        project.id
    );
    assert_eq!(
        workspace.project_for_folder(inside).unwrap().unwrap().id,
        project.id
    );

    workspace.remove_checkout(&project.id, &checkout).unwrap();
    assert!(workspace.resolve_project(inside).unwrap().is_none());
    assert!(workspace.project_for_folder(inside).unwrap().is_none());
}

#[test]
#[allow(clippy::unwrap_used)]
fn unregistering_a_folder_that_is_not_registered_is_an_error() {
    let (dir, mut workspace) = open();
    let (checkout, other) = (folder(&dir, "checkout"), folder(&dir, "other"));
    let project = workspace.create_project("P", &checkout).unwrap();
    assert!(matches!(
        workspace.remove_checkout(&project.id, &other),
        Err(Error::CheckoutNotRegistered(name)) if name == "P"
    ));
    assert_eq!(
        workspace.show_project(&project.id).unwrap().paths,
        vec![checkout]
    );
}

#[test]
#[allow(clippy::unwrap_used)]
fn removing_a_checkout_from_an_archived_project_preserves_its_checkouts() {
    let (dir, mut workspace) = open();
    let checkout = folder(&dir, "repo");
    let project = workspace.create_project("P", &checkout).unwrap();

    workspace.set_project_archived(&project.id, true).unwrap();
    assert!(matches!(
        workspace.remove_checkout(&project.id, &checkout),
        Err(Error::ProjectArchived(name)) if name == "P"
    ));
    assert_eq!(
        workspace.show_project(&project.id).unwrap().paths,
        vec![checkout]
    );
}

#[test]
#[allow(clippy::unwrap_used)]
fn a_ticket_title_is_one_line_of_at_most_a_thousand_characters() {
    let (_dir, mut workspace) = open();
    let ticket = workspace.create_ticket("Fine").unwrap().reference;
    let longest = "t".repeat(1000);
    let too_long = "t".repeat(1001);
    let patch = |title: &str| TicketPatch {
        title: Some(title.into()),
        ..Default::default()
    };

    // Every way to write a title applies the same rules.
    for bad in ["line one\nline two", "line one\rline two"] {
        assert!(matches!(
            workspace.create_ticket(bad),
            Err(Error::TitleNotOneLine)
        ));
        assert!(matches!(
            workspace.change_ticket(&ticket, patch(bad)),
            Err(Error::TitleNotOneLine)
        ));
        let batch = vec![BatchOperation::Create {
            name: "a".into(),
            title: bad.into(),
            project_id: None,
        }];
        assert!(matches!(
            workspace.apply_batch(batch),
            Err(Error::BatchOperation { source, .. }) if matches!(*source, Error::TitleNotOneLine)
        ));
    }
    assert!(matches!(
        workspace.create_ticket(&too_long),
        Err(Error::TitleTooLong(1000))
    ));
    assert!(matches!(
        workspace.change_ticket(&ticket, patch(&too_long)),
        Err(Error::TitleTooLong(1000))
    ));
    let request = WriteRequest::CreateTicket {
        title: too_long.clone(),
        project_id: None,
    };
    assert!(matches!(
        workspace.write(Some("limits-1"), request),
        Err(Error::TitleTooLong(1000))
    ));

    // The limit itself is allowed, and a trailing line break is only whitespace.
    assert_eq!(workspace.create_ticket(&longest).unwrap().title, longest);
    let trimmed = workspace.create_ticket("Done\n").unwrap();
    assert_eq!(trimmed.title, "Done");
    assert_eq!(workspace.list_tickets().unwrap().len(), 3);
}

#[test]
#[allow(clippy::unwrap_used)]
fn a_new_tag_is_short_and_free_of_commas_tabs_and_line_breaks() {
    let (_dir, mut workspace) = open();
    let ticket = workspace.create_ticket("Tagged").unwrap().reference;

    for bad in ["a,b", "a\tb", "a\nb", "a\rb", &"z".repeat(101)] {
        assert!(
            matches!(
                workspace.add_tag(&ticket, bad),
                Err(Error::InvalidTag { max: 100 })
            ),
            "{bad:?}"
        );
        let change = TicketChange {
            add_tags: vec![bad.into()],
            ..Default::default()
        };
        assert!(matches!(
            workspace.apply_ticket_change(&ticket, change),
            Err(Error::BatchOperation { source, .. }) if matches!(*source, Error::InvalidTag { .. })
        ));
    }
    let message = workspace.add_tag(&ticket, "a,b").unwrap_err().to_string();
    assert!(message.contains("at most 100 characters"), "{message}");
    assert!(
        message.contains("no commas, tabs or line breaks"),
        "{message}"
    );

    let longest = "z".repeat(100);
    let tagged = workspace.add_tag(&ticket, &longest).unwrap();
    assert_eq!(tagged.tags, [longest]);
}

#[test]
#[allow(clippy::unwrap_used)]
fn a_tag_stored_before_the_limits_can_still_be_removed() {
    let (dir, mut workspace) = open();
    let ticket = workspace.create_ticket("Old tags").unwrap().reference;
    let path = dir.path().join("workspace.sqlite3");
    let legacy = "a,b";
    let connection = rusqlite::Connection::open(&path).unwrap();
    connection
        .execute("INSERT INTO tags (name) VALUES (?1)", [legacy])
        .unwrap();
    connection
        .execute(
            "INSERT INTO ticket_tags (ticket_id, tag_name) SELECT id, ?1 FROM tickets WHERE reference = ?2",
            [legacy, ticket.as_str()],
        )
        .unwrap();
    assert_eq!(workspace.show_ticket(&ticket).unwrap().tags, [legacy]);
    assert!(
        workspace
            .remove_tag(&ticket, legacy)
            .unwrap()
            .tags
            .is_empty()
    );
}

#[test]
#[allow(clippy::unwrap_used)]
fn a_batch_error_names_the_batchs_own_tickets_by_their_local_names() {
    let (_dir, mut workspace) = open();
    let before = workspace.create_ticket("Existing").unwrap().reference;
    let blocks = |ticket: &str, blocker: &str| BatchOperation::Change {
        ticket: ticket.into(),
        change: Box::new(TicketChange {
            add_blockers: vec![blocker.into()],
            ..Default::default()
        }),
    };
    let create = |name: &str| BatchOperation::Create {
        name: name.into(),
        title: name.to_uppercase(),
        project_id: None,
    };

    let error = workspace
        .apply_batch(vec![
            create("a"),
            create("b"),
            blocks("$a", "$b"),
            blocks("$b", "$a"),
        ])
        .unwrap_err();
    let message = error.to_string();
    assert!(message.starts_with("batch operation 3: "), "{message}");
    assert!(
        message.contains("$a") && message.contains("$b"),
        "{message}"
    );
    assert!(!message.contains("T-"), "{message}");
    // The cause is still the dependency cycle.
    assert_eq!(error.kind(), ticketd_core::FailureKind::Cycle);

    // A ticket that existed before the batch keeps its real reference.
    let error = workspace
        .apply_batch(vec![
            create("c"),
            blocks("$c", &before),
            blocks(&before, "$c"),
        ])
        .unwrap_err()
        .to_string();
    assert!(error.contains(&before) && error.contains("$c"), "{error}");
    assert_eq!(workspace.list_tickets().unwrap().len(), 1);
}
