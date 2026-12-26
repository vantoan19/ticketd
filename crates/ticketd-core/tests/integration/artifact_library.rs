//! The Artifact library: what it lists and filters, archiving, favorites and version
//! notes, on one desktop and between two.
#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.

use std::{fs, path::Path};

use ticketd_core::{
    Artifact, ArtifactEdit, ArtifactLibraryEntry, ArtifactLibraryQuery, ArtifactLibraryView,
    ArtifactLookup, ArtifactLookupOutcome, ArtifactOwner, ArtifactPin, ArtifactRevision,
    ArtifactSaveStatus, ArtifactSource, ArtifactTarget, ArtifactType, NewArtifact,
    NewArtifactMember, TicketPatch, Workspace, sync::AttachmentDownload,
};

use crate::support::sync_desks::desks;

fn open(directory: &Path) -> Workspace {
    Workspace::open(directory.join("workspace.sqlite3")).unwrap()
}

fn member(directory: &Path, name: &str, contents: &str) -> NewArtifactMember {
    let path = directory.join(name);
    fs::write(&path, contents).unwrap();
    NewArtifactMember {
        name: Some(name.into()),
        role: "screen".into(),
        source: ArtifactSource::Path(path),
    }
}

fn new(title: &str, members: Vec<NewArtifactMember>) -> NewArtifact {
    let primary = members[0].name.clone();
    NewArtifact {
        title: title.into(),
        summary: None,
        artifact_type: ArtifactType::Image,
        members,
        primary,
        agent: Some("Designer".into()),
        alternative_of: None,
        note: None,
    }
}

fn save(workspace: &mut Workspace, directory: &Path, title: &str) -> Artifact {
    let file = format!("{title}.png");
    workspace
        .save_artifact(title, new(title, vec![member(directory, &file, title)]))
        .unwrap()
}

fn revision(
    expected: &str,
    members: Vec<NewArtifactMember>,
    note: Option<&str>,
) -> ArtifactRevision {
    let primary = members[0].name.clone();
    ArtifactRevision {
        expected_version_id: expected.into(),
        members,
        primary,
        agent: Some("Designer".into()),
        note: note.map(str::to_owned),
    }
}

fn query() -> ArtifactLibraryQuery {
    ArtifactLibraryQuery {
        limit: 100,
        ..Default::default()
    }
}

fn list(workspace: &Workspace, query: ArtifactLibraryQuery) -> Vec<ArtifactLibraryEntry> {
    workspace.artifact_library(&query).unwrap().entries
}

#[test]
fn a_video_stands_for_itself_unless_a_picture_was_saved_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = open(dir.path());
    let film = |name: &str| member(dir.path(), name, "film");
    let poster = member(dir.path(), "poster.png", "poster");
    workspace
        .save_artifact("alone", new("Alone", vec![film("alone.mp4")]))
        .unwrap();
    workspace
        .save_artifact("both", new("Both", vec![film("both.mp4"), poster]))
        .unwrap();

    let covers: Vec<_> = list(&workspace, query())
        .into_iter()
        .map(|entry| (entry.title, entry.thumbnail.unwrap().locator))
        .collect();

    let cover = |title: &str| &covers.iter().find(|(name, _)| name == title).unwrap().1;
    assert!(cover("Alone").ends_with("alone.mp4"));
    assert!(cover("Both").ends_with("poster.png"));
}

fn titles(workspace: &Workspace, query: ArtifactLibraryQuery) -> Vec<String> {
    let mut titles: Vec<_> = list(workspace, query)
        .into_iter()
        .map(|entry| entry.title)
        .collect();
    titles.sort();
    titles
}

fn view(view: ArtifactLibraryView) -> ArtifactLibraryQuery {
    ArtifactLibraryQuery { view, ..query() }
}

#[test]
fn a_new_version_moves_an_artifact_to_the_top_and_a_rename_does_not() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = open(directory.path());
    let older = save(&mut workspace, directory.path(), "older");
    std::thread::sleep(std::time::Duration::from_millis(5));
    save(&mut workspace, directory.path(), "newer");
    let order = |workspace: &Workspace| {
        list(workspace, query())
            .into_iter()
            .map(|entry| entry.id)
            .collect::<Vec<_>>()
    };
    let before = order(&workspace);
    assert_eq!(before[1], older.id);

    workspace
        .edit_artifact(
            &older.id,
            ArtifactEdit {
                title: Some("renamed".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(order(&workspace), before);

    std::thread::sleep(std::time::Duration::from_millis(5));
    let changed = member(directory.path(), "older.png", "changed");
    workspace
        .revise_artifact(
            "r",
            &older.id,
            revision(&older.version.id, vec![changed], None),
        )
        .unwrap();
    let entry = list(&workspace, query()).remove(0);
    assert_eq!((entry.id, entry.number), (older.id, 2));
    assert_eq!(entry.author.as_deref(), Some("Designer"));
    assert!(!entry.incomplete);
    assert_eq!(entry.thumbnail.unwrap().attachment_id.len(), 36);
}

#[test]
fn projects_come_from_linked_work_and_a_ticket_link_is_not_its_plans() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = open(directory.path());
    let folder = |name: &str| {
        let path = directory.path().join(name);
        fs::create_dir(&path).unwrap();
        path.to_str().unwrap().to_owned()
    };
    let shop = workspace
        .create_project("Shop", &folder("shop"))
        .unwrap()
        .id;
    let studio = workspace
        .create_project("Studio", &folder("studio"))
        .unwrap()
        .id;
    let plan = workspace.create_plan("Checkout").unwrap().id;
    let in_plan = workspace
        .create_ticket_in_project("Pay", Some(&shop))
        .unwrap()
        .reference;
    workspace
        .change_ticket(
            &in_plan,
            TicketPatch {
                plan_id: Some(Some(plan.clone())),
                ..Default::default()
            },
        )
        .unwrap();
    let other = workspace
        .create_ticket_in_project("Print", Some(&studio))
        .unwrap()
        .reference;

    let shared = save(&mut workspace, directory.path(), "shared");
    for ticket in [&in_plan, &other] {
        workspace
            .link_artifact(
                &shared.id,
                &ArtifactOwner::Ticket(ticket.clone()),
                &ArtifactPin::Default,
                None,
            )
            .unwrap();
    }
    let planned = save(&mut workspace, directory.path(), "planned");
    workspace
        .link_artifact(
            &planned.id,
            &ArtifactOwner::Plan(plan.clone()),
            &ArtifactPin::Default,
            None,
        )
        .unwrap();
    save(&mut workspace, directory.path(), "loose");

    let entries = list(&workspace, query());
    assert_eq!(entries.len(), 3, "each Artifact appears once");
    let entry = entries.iter().find(|entry| entry.id == shared.id).unwrap();
    let projects: Vec<_> = entry.projects.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(projects, ["Shop", "Studio"]);
    assert!(entry.plans.is_empty(), "a ticket link is not its Plan's");

    assert_eq!(
        titles(&workspace, view(ArtifactLibraryView::Unassigned)),
        ["loose"]
    );
    assert_eq!(
        titles(
            &workspace,
            ArtifactLibraryQuery {
                project_id: Some(shop),
                ..query()
            }
        ),
        ["planned", "shared"]
    );
    assert_eq!(
        titles(
            &workspace,
            ArtifactLibraryQuery {
                plan_id: Some(plan),
                ..query()
            }
        ),
        ["planned"]
    );
    assert_eq!(
        titles(
            &workspace,
            ArtifactLibraryQuery {
                ticket_id: Some(other.clone()),
                project_id: Some(studio),
                text: "shar designer".into(),
                types: vec![ArtifactType::Image],
                author: Some("Designer".into()),
                ..query()
            }
        ),
        ["shared"]
    );
    let filters = workspace.artifact_library_filters().unwrap();
    assert_eq!(filters.authors, ["Designer"]);
    assert_eq!(filters.tickets.len(), 2);
    assert_eq!(filters.plans.len(), 1);
}

#[test]
fn archiving_keeps_everything_and_leaves_ordinary_views_and_agent_lookup() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = open(directory.path());
    let saved = save(&mut workspace, directory.path(), "cover");
    let ticket = workspace.create_ticket("Cover").unwrap().reference;
    workspace
        .link_artifact(
            &saved.id,
            &ArtifactOwner::Ticket(ticket.clone()),
            &ArtifactPin::Default,
            None,
        )
        .unwrap();
    workspace.set_artifact_favorite(&saved.id, true).unwrap();
    let uri = workspace
        .artifact_uri(&saved.id, &ArtifactPin::Default)
        .unwrap();

    let archived = workspace.set_artifact_archived(&saved.id, true).unwrap();
    assert!(archived.archived && archived.favorite);
    assert!(titles(&workspace, query()).is_empty());
    assert!(titles(&workspace, view(ArtifactLibraryView::Favorites)).is_empty());
    assert_eq!(
        titles(&workspace, view(ArtifactLibraryView::Archived)),
        ["cover"]
    );
    assert!(matches!(
        workspace.resolve_artifact_uri(&uri).unwrap().target,
        ArtifactTarget::Version { .. }
    ));
    let by_ticket = workspace
        .find_artifact(&ArtifactLookup {
            ticket: Some(ticket),
            query: Some("cover".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(by_ticket.outcome, ArtifactLookupOutcome::New);
    let by_target = workspace
        .find_artifact(&ArtifactLookup {
            targets: vec![saved.id.clone()],
            ..Default::default()
        })
        .unwrap();
    assert_eq!(by_target.outcome, ArtifactLookupOutcome::Continue);

    let back = workspace.set_artifact_archived(&saved.id, false).unwrap();
    assert!(!back.archived);
    assert_eq!(back.version, saved.version);
    assert_eq!(
        titles(&workspace, view(ArtifactLibraryView::Favorites)),
        ["cover"]
    );
}

#[test]
fn a_version_note_stays_with_its_version_and_alone_adds_none() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = open(directory.path());
    let mut first = new("pay", vec![member(directory.path(), "pay.png", "one")]);
    first.note = Some(" First checkout flow ".into());
    let saved = workspace.save_artifact("s", first).unwrap();
    assert_eq!(saved.version.note.as_deref(), Some("First checkout flow"));

    let same = member(directory.path(), "pay.png", "one");
    let unchanged = workspace
        .revise_artifact(
            "same",
            &saved.id,
            revision(&saved.version.id, vec![same], Some("only words")),
        )
        .unwrap();
    assert_eq!(unchanged.status, ArtifactSaveStatus::Unchanged);

    let changed = member(directory.path(), "pay.png", "two");
    workspace
        .revise_artifact(
            "next",
            &saved.id,
            revision(&saved.version.id, vec![changed], Some("Show a retry")),
        )
        .unwrap();
    let notes: Vec<_> = workspace
        .artifact_history(&saved.id)
        .unwrap()
        .into_iter()
        .map(|entry| entry.note)
        .collect();
    assert_eq!(
        notes,
        [
            Some("First checkout flow".to_owned()),
            Some("Show a retry".to_owned())
        ]
    );
}

#[test]
fn a_page_rechecks_its_primary_and_uses_the_first_available_picture_in_member_order() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = open(directory.path());
    for title in ["one", "two"] {
        let picture = |name| member(directory.path(), name, title);
        let mut cover = new(
            title,
            vec![picture("z.png"), picture("a.png"), picture("main.png")],
        );
        cover.primary = Some("main.png".into());
        workspace.save_artifact(title, cover).unwrap();
    }
    let all = list(&workspace, query());
    let page = |offset| {
        workspace
            .artifact_library(&ArtifactLibraryQuery {
                limit: 1,
                offset,
                ..query()
            })
            .unwrap()
    };
    let last = page(1);
    assert_eq!(last.total, 2);
    assert_eq!(last.entries, all[1..]);
    assert_eq!(last.entries[0].member_count, 3);
    let thumbnail = last.entries[0].thumbnail.as_ref().unwrap();
    assert!(thumbnail.locator.ends_with("main.png"));
    let bytes = directory
        .path()
        .join("workspace.sqlite3.attachments")
        .join(&thumbnail.locator);
    let offline = directory.path().join("offline");
    fs::rename(&bytes, &offline).unwrap();
    let fallback = page(1).entries.remove(0);
    assert!(fallback.incomplete);
    assert_eq!(fallback.primary, "main.png");
    assert!(fallback.thumbnail.unwrap().locator.ends_with("z.png"));

    fs::rename(offline, bytes).unwrap();
    assert_eq!(page(1), last);
    let beyond = page(2);
    assert_eq!(beyond.total, 2);
    assert!(beyond.entries.is_empty());
}

#[test]
fn a_missing_member_marks_the_entry_incomplete() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = open(directory.path());
    let saved = save(&mut workspace, directory.path(), "gone");
    let member = &saved.version.members[0];
    fs::remove_dir_all(
        directory
            .path()
            .join("workspace.sqlite3.attachments")
            .join(&member.file_id),
    )
    .unwrap();
    let entry = list(&workspace, query()).remove(0);
    assert!(entry.incomplete);
    assert_eq!(entry.thumbnail, None);
}

#[test]
fn archive_favorite_and_notes_cross_two_desktops() {
    let world = desks();
    let (mut studio, ..) = world.uploaded("Studio desktop");
    let directory = world.directory.path();
    let saved = save(&mut studio, directory, "print");
    studio.sync_now(&world.remote).unwrap();
    let mut laptop = world.joined("Laptop", AttachmentDownload::Automatic);
    laptop.sync_now(&world.remote).unwrap();

    // One archives and marks it while the other, not yet knowing, saves a version.
    studio.set_artifact_archived(&saved.id, true).unwrap();
    studio.set_artifact_favorite(&saved.id, true).unwrap();
    let changed = member(directory, "print.png", "second");
    laptop
        .revise_artifact(
            "r",
            &saved.id,
            revision(&saved.version.id, vec![changed], Some("Warmer sky")),
        )
        .unwrap();
    studio.sync_now(&world.remote).unwrap();
    laptop.sync_now(&world.remote).unwrap();
    studio.sync_now(&world.remote).unwrap();

    for desk in [&studio, &laptop] {
        let artifact = desk.artifact(&saved.id, None).unwrap();
        assert!(artifact.archived && artifact.favorite);
        assert_eq!(artifact.version.number, 2);
        assert_eq!(artifact.version.note.as_deref(), Some("Warmer sky"));
        assert_eq!(desk.sync_conflicts().unwrap(), []);
    }

    // Clearing the marks travels too.
    laptop.set_artifact_archived(&saved.id, false).unwrap();
    laptop.set_artifact_favorite(&saved.id, false).unwrap();
    laptop.sync_now(&world.remote).unwrap();
    studio.sync_now(&world.remote).unwrap();
    let artifact = studio.artifact(&saved.id, None).unwrap();
    assert!(!artifact.archived && !artifact.favorite);
}

#[test]
fn a_time_bound_means_the_same_moment_however_it_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = open(dir.path());
    save(&mut workspace, dir.path(), "One");
    let changed = list(&workspace, query())[0].changed_at.clone();
    let second = format!("{}Z", &changed[..19]);
    let elsewhere = chrono::DateTime::parse_from_rfc3339(&second)
        .unwrap()
        .with_timezone(&chrono::FixedOffset::east_opt(7 * 3600).unwrap())
        .to_rfc3339();

    for bound in [&second, &elsewhere, &changed[..10].to_owned()] {
        let since = ArtifactLibraryQuery {
            changed_since: Some(bound.clone()),
            ..query()
        };
        let until = ArtifactLibraryQuery {
            changed_until: Some(bound.clone()),
            ..query()
        };
        assert_eq!(list(&workspace, since).len(), 1, "since {bound}");
        assert_eq!(list(&workspace, until).len(), 1, "until {bound}");
    }
}
