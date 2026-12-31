#![allow(clippy::unwrap_used, clippy::panic)] // Setup and assertions that fail fail the test.

use std::{fs, path::Path};

use ticketd_core::{
    ARTIFACT_DESIGN_MEMBER, Artifact, ArtifactDesign, ArtifactDesignStatus, ArtifactRevision,
    ArtifactSource, ArtifactType, DesignOmission, DesignPosition, NewArtifact, NewArtifactMember,
    Workspace,
};

fn workspace() -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    (dir, workspace)
}

fn save(
    workspace: &mut Workspace,
    folder: &Path,
    request: &str,
    files: &[(&str, &str)],
) -> Artifact {
    let members = files
        .iter()
        .map(|(name, contents)| {
            let path = folder.join(name);
            fs::write(&path, contents).unwrap();
            NewArtifactMember {
                name: None,
                role: "part".into(),
                source: ArtifactSource::Path(path),
            }
        })
        .collect();
    workspace
        .save_artifact(
            request,
            NewArtifact {
                title: "Checkout flow".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members,
                primary: Some(files[0].0.into()),
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap()
}

const LIST: &str = r##"{
  "screens": [{"id": "payment", "title": "Payment", "size": {"width": 340, "height": 648},
               "file": "index.html", "hash": "#payment", "note": "ignored"}],
  "states": [{"id": "declined", "title": "Card declined", "screen": "payment", "hash": "declined"}],
  "flows": [{"id": "failed", "title": "Failed card", "steps": ["payment", "declined"]}],
  "extra": true
}"##;

#[test]
fn a_version_names_its_screens_states_and_flows() {
    let (dir, mut workspace) = workspace();
    let saved = save(
        &mut workspace,
        dir.path(),
        "one",
        &[("index.html", "<p>pay</p>"), (ARTIFACT_DESIGN_MEMBER, LIST)],
    );
    let ArtifactDesignStatus::Ready { design } =
        workspace.artifact_design(&saved.id, None).unwrap()
    else {
        panic!("the list should be usable");
    };
    assert_eq!(design.screens[0].destination.hash, "payment");
    assert_eq!(design.states[0].destination.file, "index.html");
    assert_eq!(design.flows[0].steps, ["payment", "declined"]);
    assert!(design.omitted.is_empty(), "{:?}", design.omitted);
}

/// What the version that holds `list` says about it.
fn read_list(list: &str) -> ArtifactDesignStatus {
    let (dir, mut workspace) = workspace();
    let saved = save(
        &mut workspace,
        dir.path(),
        "one",
        &[("index.html", "<p>pay</p>"), (ARTIFACT_DESIGN_MEMBER, list)],
    );
    workspace.artifact_design_check(&saved)
}

fn ready(list: &str) -> ArtifactDesign {
    match read_list(list) {
        ArtifactDesignStatus::Ready { design } => design,
        other => panic!("the list should be usable: {other:?}"),
    }
}

/// A list of `bag` and `pay` with `rest` added to it.
fn shop(rest: &str) -> String {
    let screen = |id: &str| {
        format!(
            r#"{{"id":"{id}","title":"{id}","size":{{"width":390,"height":844}},"file":"index.html"}}"#
        )
    };
    format!(
        "{{\"screens\":[{},{}]{rest}}}",
        screen("bag"),
        screen("pay")
    )
}

#[test]
fn a_list_that_cannot_be_read_or_has_no_usable_screen_is_not_used() {
    let cases = [
        ("{".to_owned(), "not a list"),
        (r#"{"screens":{}}"#.into(), "not a list"),
        (r#"{"screens":[]}"#.into(), "names no screen"),
        (LIST.replace("\"index.html\"", "\"pay.html\""), "not a page"),
        (LIST.replace("648", "12"), "size outside"),
    ];
    for (list, expected) in cases {
        let ArtifactDesignStatus::Invalid { problem } = read_list(&list) else {
            panic!("{list} should not be used");
        };
        assert!(problem.contains(expected), "{problem}");
    }
}

#[test]
fn one_bad_entry_leaves_out_only_itself_and_is_named() {
    // What is added to a list of two screens, and the one thing said about it.
    let cases: &[(&str, &str, &str, bool)] = &[
        (
            r#","states":[{"id":"bag","title":"Again","screen":"pay"}]"#,
            "bag",
            "which an earlier entry has",
            true,
        ),
        (
            r#","states":[{"id":"no","title":"Declined","screen":"card"}]"#,
            "no",
            "not a screen",
            true,
        ),
        (r#","states":[7]"#, "State 1", "not an object", true),
        (r#","states":7"#, "states", "not a list", true),
        (
            r#","flows":[{"id":"buy","title":"Buy","steps":["bag","card","pay"]}]"#,
            "buy",
            "'card', which is no screen or state",
            false,
        ),
        (
            r#","flows":[{"id":"buy","title":"Buy","steps":[]}]"#,
            "buy",
            "no steps",
            true,
        ),
        (
            r#","pages":[{"id":"shop"}]"#,
            "shop",
            "no one-line title",
            true,
        ),
        (
            r#","sections":[{"id":"s","title":"Buy"}]"#,
            "s",
            "neither screens nor a position",
            true,
        ),
        (
            r#","sections":[{"id":"s","title":"Buy","screens":["bag"],"page":"nowhere"}]"#,
            "s",
            "names a page",
            false,
        ),
        (
            r#","notes":[{"id":"n","text":"  "}]"#,
            "n",
            "has no text",
            true,
        ),
        (
            r#","notes":[{"id":"n","text":"Hi","width":90}]"#,
            "n",
            "width outside",
            false,
        ),
        (
            r#","notes":[{"id":"n","text":"Hi","section":"gone"}]"#,
            "n",
            "names a section",
            false,
        ),
        (
            r#","notes":[{"id":"n","text":"Hi","position":{"x":1.5,"y":0}}]"#,
            "n",
            "position",
            false,
        ),
    ];
    for (rest, entry, said, left_out) in cases {
        let design = ready(&shop(rest));
        assert_eq!(design.screens.len(), 2, "{rest}");
        let [omission] = &design.omitted[..] else {
            panic!("{rest}: {:?}", design.omitted);
        };
        assert_eq!(omission.entry, *entry, "{rest}");
        assert!(omission.problem.contains(said), "{}", omission.problem);
        assert_eq!(omission.left_out, *left_out, "{rest}");
        assert!(!omission.fix.is_empty(), "{rest}");
    }
}

#[test]
fn what_follows_from_a_screen_that_is_left_out_is_not_named_again() {
    let list = r#"{
  "screens": [
    {"id": "bag", "title": "Bag", "size": {"width": 390, "height": 844}, "file": "index.html"},
    {"id": "declined", "title": "Card declined", "size": {"width": 390, "height": 844},
     "file": "../declined.html"}
  ],
  "states": [{"id": "again", "title": "Again", "screen": "declined"}],
  "sections": [{"id": "s", "title": "Buy", "screens": ["bag", "declined", "again"]}],
  "flows": [{"id": "buy", "title": "Buy", "steps": ["bag", "declined", "again"]}]
}"#;
    let design = ready(list);
    assert!(design.states.is_empty());
    assert_eq!(design.sections[0].screens, ["bag"]);
    assert_eq!(design.flows[0].steps, ["bag"]);
    let [omission] = &design.omitted[..] else {
        panic!("only the cause: {:?}", design.omitted);
    };
    let DesignOmission {
        entry,
        place,
        name,
        line,
        problem,
        ..
    } = omission;
    assert_eq!(
        (entry.as_str(), *place, name.as_str(), *line),
        ("declined", 2, "Card declined", 4)
    );
    assert!(problem.starts_with("Card declined points to '../declined.html'"));
}

#[test]
fn pages_sections_notes_and_places_are_read_and_resolved() {
    let design = ready(&shop(
        r#",
  "pages":[{"id":"shop","title":"Shop"},{"id":"trouble","title":"Trouble"}],
  "sections":[{"id":"card","title":"Card","page":"trouble","screens":["pay"],"position":{"x":0,"y":-96}}],
  "states":[{"id":"no","title":"Declined","screen":"pay","position":{"x":-100000,"y":100000}}],
  "notes":[{"id":"n","text":"Test\nfirst.","section":"card"},{"id":"m","text":"Loose","width":800}],
  "controls":[{"id":"later"}]"#,
    ));
    let pages: Vec<_> = design.screens.iter().map(|s| s.page.as_str()).collect();
    // A screen takes the page of the section that lists it, else the first. A
    // state that no section lists stands with its screen.
    assert_eq!(pages, ["shop", "trouble"]);
    assert_eq!(design.states[0].page, "trouble");
    assert_eq!(
        design.states[0].position,
        Some(DesignPosition {
            x: -100_000,
            y: 100_000
        })
    );
    assert_eq!(
        design.sections[0].position,
        Some(DesignPosition { x: 0, y: -96 })
    );
    let notes: Vec<_> = design
        .notes
        .iter()
        .map(|note| (note.page.as_str(), note.text.as_str(), note.width))
        .collect();
    assert_eq!(
        notes,
        [
            ("trouble", "Test\nfirst.", None),
            ("shop", "Loose", Some(800))
        ]
    );
    assert!(design.omitted.is_empty(), "{:?}", design.omitted);
}

#[test]
fn a_section_without_a_page_stands_where_its_screens_say() {
    let list = shop(
        r#",
  "pages":[{"id":"shop","title":"Shop"},{"id":"trouble","title":"Trouble"}],
  "sections":[{"id":"card","title":"Card","screens":["bag","pay"]}],
  "notes":[{"id":"n","text":"Test","section":"card"}]"#,
    )
    .replace(r#""id":"pay","#, r#""id":"pay","page":"trouble","#);

    let design = ready(&list);

    assert_eq!(design.sections[0].page, "trouble");
    assert_eq!(design.screens[0].page, "trouble");
    assert_eq!(design.notes[0].page, "trouble");
}

#[test]
fn what_is_over_a_limit_is_left_out_from_the_end_and_named_once() {
    let many = |count: usize, entry: &dyn Fn(usize) -> String| {
        (0..count).map(entry).collect::<Vec<_>>().join(",")
    };
    let screens = many(202, &|at| {
        format!(
            r#"{{"id":"s{at}","title":"S","size":{{"width":390,"height":844}},"file":"index.html"}}"#
        )
    });
    let long = "a".repeat(2_001);
    let design = ready(&format!(
        r#"{{"screens":[{screens}],
"states":[{{"id":"late","title":"Late","screen":"s201"}}],
"flows":[{{"id":"all","title":"All","steps":[{}]}}],
"notes":[{{"id":"n","text":"{long}"}}]}}"#,
        many(101, &|_| "\"s0\"".into())
    ));
    assert_eq!(design.screens.len(), 200);
    assert_eq!(design.flows[0].steps.len(), 100);
    assert_eq!(design.notes[0].text.len(), 2_000);
    let said: Vec<_> = design
        .omitted
        .iter()
        .map(|omission| (omission.entry.as_str(), omission.left_out))
        .collect();
    assert_eq!(said, [("Screen 201", true), ("n", false), ("all", false)]);
}

#[test]
fn a_screen_whose_file_was_removed_is_named_and_the_others_stay() {
    let (dir, mut workspace) = workspace();
    let list = shop("").replacen("index.html", "bag.html", 1);
    let saved = save(
        &mut workspace,
        dir.path(),
        "one",
        &[
            ("index.html", "<p>pay</p>"),
            ("bag.html", "<p>bag</p>"),
            (ARTIFACT_DESIGN_MEMBER, &list),
        ],
    );
    let bag = saved
        .version
        .members
        .iter()
        .find(|member| member.name == "bag.html")
        .unwrap();
    // A File that the current version holds cannot be removed.
    let next = dir.path().join("later");
    fs::create_dir(&next).unwrap();
    fs::write(next.join("bag.html"), "<p>new bag</p>").unwrap();
    workspace
        .revise_artifact(
            "two",
            &saved.id,
            ArtifactRevision {
                expected_version_id: saved.version.id.clone(),
                members: saved
                    .version
                    .members
                    .iter()
                    .map(|member| NewArtifactMember {
                        name: Some(member.name.clone()),
                        role: member.role.clone(),
                        source: if member.name == "bag.html" {
                            ArtifactSource::Path(next.join("bag.html"))
                        } else {
                            ArtifactSource::Path(dir.path().join(&member.name))
                        },
                    })
                    .collect(),
                primary: None,
                agent: None,
                note: None,
            },
        )
        .unwrap();
    workspace
        .release_artifact_versions(
            "release",
            &saved.id,
            std::slice::from_ref(&saved.version.id),
            None,
        )
        .unwrap();
    workspace.quarantine_attachment(&bag.file_id).unwrap();

    let ArtifactDesignStatus::Ready { design } = workspace
        .artifact_design(&saved.id, Some(&saved.version.id))
        .unwrap()
    else {
        panic!("the other screen is still there");
    };
    assert_eq!(design.screens.len(), 1);
    assert_eq!(design.screens[0].id, "pay");
    assert_eq!(
        design.omitted[0].problem,
        "bag cannot be shown: its File was removed."
    );
}

/// Cleanup cannot remove a File that a kept version holds, so only a record from
/// elsewhere leaves one behind. The test writes that record itself.
#[test]
fn a_kept_design_with_a_removed_file_still_previews_the_others() {
    let (dir, mut workspace) = workspace();
    let saved = save(
        &mut workspace,
        dir.path(),
        "one",
        &[("index.html", "<p>pay</p>"), ("bag.html", "<p>bag</p>")],
    );
    let bag = saved
        .version
        .members
        .iter()
        .find(|member| member.name == "bag.html")
        .unwrap();
    rusqlite::Connection::open(dir.path().join("workspace.sqlite3"))
        .unwrap()
        .execute(
            "UPDATE attachments SET quarantined=1 WHERE id=?1",
            [&bag.file_id],
        )
        .unwrap();

    let (_, session) = workspace
        .open_artifact_html_preview(&saved.id, &saved.version.id)
        .unwrap();

    assert_eq!(session.read("index.html").unwrap().bytes, b"<p>pay</p>");
    assert!(session.read("bag.html").is_err());
    session.ensure_available(&workspace).unwrap();
}

#[test]
fn a_preview_serves_only_the_files_of_its_own_version() {
    let (dir, mut workspace) = workspace();
    let saved = save(
        &mut workspace,
        dir.path(),
        "one",
        &[("index.html", "<p>first</p>"), ("app.js", "let one")],
    );
    let other = save(
        &mut workspace,
        dir.path(),
        "two",
        &[("index.html", "<p>second</p>"), ("secret.js", "let two")],
    );
    assert_eq!(
        workspace.artifact_design(&saved.id, None).unwrap(),
        ArtifactDesignStatus::None
    );
    let (pages, session) = workspace
        .open_artifact_html_preview(&saved.id, &saved.version.id)
        .unwrap();
    assert_eq!(pages.default_entry, "index.html");
    assert_eq!(session.read("index.html").unwrap().bytes, b"<p>first</p>");
    assert_eq!(
        session.read("app.js").unwrap().media_type,
        "text/javascript; charset=utf-8"
    );
    assert!(session.read("secret.js").is_err());
    // Another Artifact's version ID does not open through this one.
    assert!(
        workspace
            .open_artifact_html_preview(&saved.id, &other.version.id)
            .is_err()
    );
}

#[test]
fn a_damaged_zip_is_named_by_its_file() {
    let (dir, mut workspace) = workspace();
    let members = [
        ("prototype", "checkout.zip", "not a zip"),
        (ARTIFACT_DESIGN_MEMBER, ARTIFACT_DESIGN_MEMBER, LIST),
    ]
    .map(|(name, filename, contents)| {
        let path = dir.path().join(filename);
        fs::write(&path, contents).unwrap();
        NewArtifactMember {
            name: Some(name.into()),
            role: "part".into(),
            source: ArtifactSource::Path(path),
        }
    });
    let saved = workspace
        .save_artifact(
            "zip",
            NewArtifact {
                title: "Checkout flow".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members: members.into(),
                primary: Some("prototype".into()),
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap();

    let ArtifactDesignStatus::Invalid { problem } = workspace.artifact_design_check(&saved) else {
        panic!("a damaged ZIP has no usable list");
    };
    let refused = workspace
        .open_artifact_html_preview(&saved.id, &saved.version.id)
        .map(|_| ())
        .unwrap_err()
        .to_string();
    for said in [problem, refused] {
        assert!(said.contains("checkout.zip"), "{said}");
        assert!(!said.contains("prototype"), "{said}");
    }
}

/// Every file under `folder` with exactly these contents.
fn holding(folder: &Path, contents: &str) -> Vec<std::path::PathBuf> {
    fs::read_dir(folder)
        .unwrap()
        .flat_map(|entry| {
            let path = entry.unwrap().path();
            if path.is_dir() {
                holding(&path, contents)
            } else if fs::read(&path).is_ok_and(|bytes| bytes == contents.as_bytes()) {
                vec![path]
            } else {
                Vec::new()
            }
        })
        .collect()
}

#[test]
fn a_page_missing_when_its_preview_opened_stays_unserved_until_a_new_one() {
    let (dir, mut workspace) = workspace();
    let members = dir.path().join("members");
    fs::create_dir(&members).unwrap();
    let saved = save(
        &mut workspace,
        &members,
        "one",
        &[("index.html", "<p>first</p>"), ("app.js", "let one")],
    );
    fs::remove_dir_all(&members).unwrap();
    let kept = holding(dir.path(), "let one");
    let [kept] = &kept[..] else {
        panic!("one stored copy, found {kept:?}");
    };
    let aside = dir.path().join("aside");
    fs::rename(kept, &aside).unwrap();

    let (_, session) = workspace
        .open_artifact_html_preview(&saved.id, &saved.version.id)
        .unwrap();
    assert!(session.read("index.html").is_ok());
    assert!(session.read("app.js").is_err());
    session.ensure_available(&workspace).unwrap();

    // Its bytes arrive, as by sync: the viewer is told to open the version again.
    fs::rename(&aside, kept).unwrap();
    assert!(session.ensure_available(&workspace).is_err());
}

#[test]
fn a_file_changed_after_its_preview_checked_it_is_not_served() {
    let (dir, mut workspace) = workspace();
    let members = dir.path().join("members");
    fs::create_dir(&members).unwrap();
    let saved = save(
        &mut workspace,
        &members,
        "one",
        &[("index.html", "<p>one</p>")],
    );
    fs::remove_dir_all(&members).unwrap();
    let (_, session) = workspace
        .open_artifact_html_preview(&saved.id, &saved.version.id)
        .unwrap();
    let kept = holding(dir.path(), "<p>one</p>");
    let [kept] = &kept[..] else {
        panic!("one stored copy, found {kept:?}");
    };

    let mut permissions = fs::metadata(kept).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(kept, permissions).unwrap();
    fs::write(kept, "<p>another and longer</p>").unwrap();

    assert!(session.read("index.html").is_err());
    assert!(session.ended());
}

#[test]
fn a_view_says_which_files_were_removed() {
    let (dir, mut workspace) = workspace();
    let first = save(
        &mut workspace,
        dir.path(),
        "one",
        &[("index.html", "<p>one</p>")],
    );
    let folder = dir.path().join("later");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("index.html"), "<p>two</p>").unwrap();
    workspace
        .revise_artifact(
            "two",
            &first.id,
            ArtifactRevision {
                expected_version_id: first.version.id.clone(),
                members: vec![NewArtifactMember {
                    name: Some("index.html".into()),
                    role: "part".into(),
                    source: ArtifactSource::Path(folder.join("index.html")),
                }],
                primary: None,
                agent: None,
                note: None,
            },
        )
        .unwrap();
    let removed = |workspace: &Workspace| {
        workspace
            .artifact_view(&first.id, Some(&first.version.id))
            .unwrap()
            .files[0]
            .removed
    };
    assert!(!removed(&workspace));
    workspace
        .release_artifact_versions(
            "release",
            &first.id,
            std::slice::from_ref(&first.version.id),
            None,
        )
        .unwrap();
    workspace
        .quarantine_attachment(&first.version.members[0].file_id)
        .unwrap();
    assert!(removed(&workspace));
}

/// Saves the next version: `files` over the members of `from`, by name.
fn next_version(
    workspace: &mut Workspace,
    folder: &Path,
    request: &str,
    from: &Artifact,
    files: &[(&str, &str)],
) -> Artifact {
    let kept = from
        .version
        .members
        .iter()
        .filter(|member| files.iter().all(|(name, _)| *name != member.name))
        .map(|member| NewArtifactMember {
            name: Some(member.name.clone()),
            role: member.role.clone(),
            source: ArtifactSource::Member(member.name.clone()),
        });
    let written = files.iter().map(|(name, contents)| {
        let path = folder.join(name);
        fs::write(&path, contents).unwrap();
        NewArtifactMember {
            name: Some((*name).into()),
            role: "part".into(),
            source: ArtifactSource::Path(path),
        }
    });
    let members = kept.chain(written).collect();
    workspace
        .revise_artifact(
            request,
            &from.id,
            ArtifactRevision {
                expected_version_id: from.version.id.clone(),
                members,
                primary: None,
                agent: Some("codex".into()),
                note: Some("Put the total above Pay".into()),
            },
        )
        .unwrap();
    workspace.artifact(&from.id, None).unwrap()
}

fn screens(entries: &[(&str, u32)]) -> String {
    let entries: Vec<_> = entries
        .iter()
        .map(|(id, width)| {
            format!(
                r#"{{"id":"{id}","title":"{id}","size":{{"width":{width},"height":600}},"file":"{id}.html"}}"#
            )
        })
        .collect();
    format!(r#"{{"screens":[{}]}}"#, entries.join(","))
}

#[test]
fn a_version_says_which_screens_it_added_removed_resized_and_changed() {
    let (dir, mut workspace) = workspace();
    let list = screens(&[("bag", 390), ("pay", 390), ("done", 390), ("old", 390)]);
    let first = save(
        &mut workspace,
        dir.path(),
        "one",
        &[
            ("bag.html", "<p>bag</p>"),
            ("pay.html", "<p>pay</p>"),
            ("done.html", "<p>done</p>"),
            ("old.html", "<p>old</p>"),
            (ARTIFACT_DESIGN_MEMBER, &list),
        ],
    );
    assert_eq!(
        workspace
            .design_changes(&first.id, &first.version.id)
            .unwrap(),
        None
    );
    let list = screens(&[("bag", 800), ("pay", 390), ("done", 390), ("new", 390)]);
    let second = next_version(
        &mut workspace,
        dir.path(),
        "two",
        &first,
        &[
            ("pay.html", "<p>total</p>"),
            ("new.html", "<p>new</p>"),
            (ARTIFACT_DESIGN_MEMBER, &list),
        ],
    );
    let changes = workspace
        .design_changes(&second.id, &second.version.id)
        .unwrap()
        .unwrap();
    assert_eq!(changes.base_version_id, first.version.id);
    assert_eq!(changes.base_number, 1);
    assert_eq!(changes.note.as_deref(), Some("Put the total above Pay"));
    assert_eq!(changes.by.as_deref(), Some("codex"));
    assert!(changes.comparable);
    assert_eq!(changes.added, ["new"]);
    assert_eq!(changes.removed.len(), 1);
    assert_eq!(changes.removed[0].id, "old");
    assert_eq!(changes.changed, ["bag", "pay"]);
    assert_eq!(changes.resized, ["bag"]);
    assert!(changes.maybe.is_empty(), "{:?}", changes.maybe);
}

#[test]
fn screens_that_share_a_changed_file_are_left_to_their_pictures() {
    let (dir, mut workspace) = workspace();
    let first = save(
        &mut workspace,
        dir.path(),
        "one",
        &[
            ("index.html", "<p>pay</p>"),
            (ARTIFACT_DESIGN_MEMBER, LIST),
            ("look.css", "p{}"),
        ],
    );
    let second = next_version(
        &mut workspace,
        dir.path(),
        "two",
        &first,
        &[("index.html", "<p>pay now</p>")],
    );
    let changes = workspace
        .design_changes(&second.id, &second.version.id)
        .unwrap()
        .unwrap();
    assert_eq!(changes.maybe, ["payment", "declined"]);
    assert!(changes.changed.is_empty(), "{:?}", changes.changed);

    // Only a flow's name differs: nothing on any screen can have changed.
    let renamed = LIST.replace("Failed card", "Card failed");
    let third = next_version(
        &mut workspace,
        dir.path(),
        "three",
        &second,
        &[(ARTIFACT_DESIGN_MEMBER, &renamed)],
    );
    let changes = workspace
        .design_changes(&third.id, &third.version.id)
        .unwrap()
        .unwrap();
    assert!(changes.maybe.is_empty() && changes.changed.is_empty());
}
