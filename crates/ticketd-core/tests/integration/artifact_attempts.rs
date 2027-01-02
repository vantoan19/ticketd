#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.

use std::{
    fs,
    path::{Path, PathBuf},
};

use rusqlite::Connection;
use ticketd_core::{
    Artifact, ArtifactAttempt, ArtifactAttemptAdd, ArtifactAttemptFinish, ArtifactAttemptReason,
    ArtifactAttemptState, ArtifactAttemptTarget, ArtifactLibraryQuery, ArtifactRevision,
    ArtifactSaveStatus, ArtifactSource, ArtifactType, NewArtifact, NewArtifactAttempt,
    NewArtifactMember, Workspace,
};

const SCREENS: usize = 12;

struct Desk {
    dir: tempfile::TempDir,
}

impl Desk {
    /// A Design with v3 current and the Files of the next twelve screens on disk.
    fn new() -> (Self, Workspace, Artifact) {
        let desk = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        let mut workspace = Workspace::open(desk.database()).unwrap();
        let screens: Vec<String> = (1..=SCREENS)
            .map(|n| {
                desk.file(&format!("s{n}.html"), &format!("<p>screen {n}</p>"));
                format!(
                    r#"{{"id":"s{n}","title":"Screen {n}","size":{{"width":390,"height":844}},"file":"s{n}.html"}}"#
                )
            })
            .collect();
        desk.file(
            "ticketd-design.json",
            &format!(r#"{{"screens":[{}]}}"#, screens.join(",")),
        );
        let first = desk.file("cover.html", "v1");
        let mut artifact = workspace
            .save_artifact(
                "v1",
                NewArtifact {
                    title: "Checkout".into(),
                    summary: None,
                    artifact_type: ArtifactType::Design,
                    members: vec![member(&first)],
                    primary: None,
                    agent: None,
                    alternative_of: None,
                    note: None,
                },
            )
            .unwrap();
        for version in ["v2", "v3"] {
            artifact = desk.revise(&mut workspace, &artifact, version);
        }
        (desk, workspace, artifact)
    }

    fn database(&self) -> PathBuf {
        self.dir.path().join("workspace.sqlite3")
    }

    fn file(&self, name: &str, contents: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        fs::write(&path, contents).unwrap();
        path
    }

    fn folders(&self) -> usize {
        fs::read_dir(self.dir.path().join("workspace.sqlite3.attachments"))
            .unwrap()
            .filter(|entry| entry.as_ref().unwrap().path().is_dir())
            .count()
    }

    fn revise(&self, workspace: &mut Workspace, artifact: &Artifact, text: &str) -> Artifact {
        let page = self.file("cover.html", text);
        workspace
            .revise_artifact(
                &format!("revise-{text}"),
                &artifact.id,
                ArtifactRevision {
                    expected_version_id: artifact.current_version_id.clone(),
                    members: vec![member(&page)],
                    primary: None,
                    agent: None,
                    note: None,
                },
            )
            .unwrap()
            .artifact
    }

    fn start(&self, workspace: &mut Workspace, artifact: &Artifact) -> ArtifactAttempt {
        workspace
            .start_artifact_attempt(
                "attempt",
                NewArtifactAttempt {
                    target: ArtifactAttemptTarget::Artifact {
                        artifact_id: artifact.id.clone(),
                        expected_version_id: None,
                    },
                    design: Some(self.dir.path().join("ticketd-design.json")),
                    unit: None,
                    total: None,
                    primary: None,
                    note: None,
                    agent: Some("designer".into()),
                },
            )
            .unwrap()
    }

    fn add(
        &self,
        workspace: &mut Workspace,
        id: &str,
        screen: usize,
    ) -> Result<ArtifactAttempt, ticketd_core::Error> {
        workspace.add_artifact_attempt_part(
            id,
            ArtifactAttemptAdd {
                screen: Some(format!("s{screen}")),
                members: vec![member(&self.dir.path().join(format!("s{screen}.html")))],
                done: None,
            },
        )
    }

    fn eight(&self, workspace: &mut Workspace, artifact: &Artifact) -> String {
        let id = self.start(workspace, artifact).id;
        for screen in 1..=8 {
            self.add(workspace, &id, screen).unwrap();
        }
        id
    }
}

fn member(path: &Path) -> NewArtifactMember {
    NewArtifactMember {
        name: None,
        role: "page".into(),
        source: ArtifactSource::Path(path.into()),
    }
}

fn finish(
    workspace: &mut Workspace,
    id: &str,
) -> Result<ticketd_core::ArtifactSave, ticketd_core::Error> {
    workspace.finish_artifact_attempt("finish", id, ArtifactAttemptFinish::default())
}

fn read(workspace: &Workspace, id: &str) -> ArtifactAttempt {
    workspace.artifact_attempt(id).unwrap().attempt
}

#[test]
fn twelve_screens_become_one_version_and_nothing_shows_before() {
    let (desk, mut workspace, artifact) = Desk::new();
    let id = desk.eight(&mut workspace, &artifact);
    let attempt = read(&workspace, &id);
    assert_eq!((attempt.number, attempt.done, attempt.planned), (4, 8, 12));
    assert_eq!(attempt.missing, ["s9", "s10", "s11", "s12"]);
    // Repeating a screen changes nothing.
    let folders = desk.folders();
    desk.add(&mut workspace, &id, 8).unwrap();
    assert_eq!(desk.folders(), folders);
    assert_eq!(workspace.artifact(&artifact.id, None).unwrap(), artifact);
    assert_eq!(workspace.artifact_history(&artifact.id).unwrap().len(), 3);

    let error = finish(&mut workspace, &id).unwrap_err().to_string();
    assert!(error.contains("s9, s10, s11, s12"), "{error}");
    for screen in 9..=SCREENS {
        desk.add(&mut workspace, &id, screen).unwrap();
    }
    let saved = finish(&mut workspace, &id).unwrap();

    assert_eq!(saved.status, ArtifactSaveStatus::Saved);
    assert_eq!(saved.artifact.version.number, 4);
    let mut names: Vec<_> = saved
        .artifact
        .version
        .members
        .iter()
        .map(|member| member.name.clone())
        .collect();
    let mut expected: Vec<_> = (1..=SCREENS).map(|n| format!("s{n}.html")).collect();
    expected.push("ticketd-design.json".into());
    names.sort();
    expected.sort();
    assert_eq!(names, expected);
    assert!(workspace.artifact_attempts(None).unwrap().is_empty());
    workspace
        .export_artifact(&artifact.id, None, desk.dir.path().join("out"))
        .unwrap();
}

#[test]
fn a_stopped_ended_or_quiet_attempt_keeps_its_screens_until_continued() {
    let (desk, mut workspace, artifact) = Desk::new();
    let id = desk.eight(&mut workspace, &artifact);
    let database = Connection::open(desk.database()).unwrap();
    let quiet = "UPDATE artifact_attempts
                 SET last_activity_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-11 minutes')";

    workspace.stop_artifact_attempt(&id).unwrap();
    let error = desk.add(&mut workspace, &id, 9).unwrap_err().to_string();
    assert!(error.contains("was stopped"), "{error}");
    assert_eq!(read(&workspace, &id).done, 8);

    workspace.continue_artifact_attempt(&id).unwrap();
    database.execute(quiet, []).unwrap();
    let attempt = read(&workspace, &id);
    assert_eq!(attempt.state, ArtifactAttemptState::Unfinished);
    assert_eq!(attempt.reason, Some(ArtifactAttemptReason::Quiet));
    assert!(desk.add(&mut workspace, &id, 9).is_err());

    workspace.continue_artifact_attempt(&id).unwrap();
    database
        .execute("UPDATE artifact_attempts SET chat_id = 'chat-1'", [])
        .unwrap();
    assert_eq!(workspace.end_chat_artifact_attempts("chat-1").unwrap(), 1);
    assert_eq!(
        read(&workspace, &id).reason,
        Some(ArtifactAttemptReason::ChatEnded)
    );
    workspace.continue_artifact_attempt(&id).unwrap();
    assert_eq!(desk.add(&mut workspace, &id, 9).unwrap().done, 9);
}

#[test]
fn a_failed_save_is_recorded_and_save_again_stores_only_what_is_missing() {
    let (desk, mut workspace, artifact) = Desk::new();
    let id = desk.eight(&mut workspace, &artifact);
    let folders = desk.folders();
    let database = Connection::open(desk.database()).unwrap();
    database
        .execute_batch(
            "CREATE TRIGGER disk_full BEFORE INSERT ON artifact_attempt_files
             WHEN NEW.name = 's9.html' BEGIN SELECT RAISE(ABORT, 'disk is full'); END;",
        )
        .unwrap();

    assert!(desk.add(&mut workspace, &id, 9).is_err());

    let detail = workspace.artifact_attempt(&id).unwrap();
    assert_eq!(
        detail.attempt.reason,
        Some(ArtifactAttemptReason::SaveFailed)
    );
    assert!(detail.attempt.error.unwrap().contains("disk is full"));
    assert!(detail.attempt.error_code.is_some());
    assert_eq!(detail.attempt.done, 8);
    assert!(detail.files.iter().all(|file| file.missing.is_none()));
    assert_eq!(desk.folders(), folders);

    database.execute_batch("DROP TRIGGER disk_full").unwrap();
    assert_eq!(
        workspace.retry_artifact_attempt(&id).unwrap(),
        ArtifactSaveStatus::Saved
    );
    let saved = read(&workspace, &id);
    assert_eq!(
        (saved.state, saved.done),
        (ArtifactAttemptState::Writing, 9)
    );
    assert_eq!(desk.folders(), folders + 1);
}

#[test]
fn an_attempt_is_no_version_and_discarding_removes_only_its_files() {
    let (desk, mut workspace, artifact) = Desk::new();
    let folders = desk.folders();
    let id = desk.eight(&mut workspace, &artifact);

    for error in [
        workspace.artifact(&id, None).unwrap_err(),
        workspace
            .accept_artifact("accept", &artifact.id, &id, None)
            .unwrap_err(),
        workspace
            .restore_artifact(
                "restore",
                &artifact.id,
                &id,
                &artifact.current_version_id,
                None,
            )
            .unwrap_err(),
        workspace
            .export_artifact(&artifact.id, Some(&id), desk.dir.path().join("out"))
            .unwrap_err(),
    ] {
        assert!(error.to_string().contains("unfinished attempt"), "{error}");
    }
    // Listing and reopening recover uploads; they must leave the attempt's folders.
    workspace.attachments(100, 0).unwrap();
    drop(workspace);
    let mut workspace = Workspace::open(desk.database()).unwrap();
    assert_eq!(workspace.attachments(100, 0).unwrap().len(), 3);
    assert_eq!(read(&workspace, &id).done, 8);
    // A save made meanwhile skips the reserved number.
    let newer = desk.revise(&mut workspace, &artifact, "by the person");
    assert_eq!(newer.version.number, 5);

    workspace.discard_artifact_attempt(&id).unwrap();

    assert!(workspace.artifact_attempt(&id).is_err());
    // Only the new version's own File is left beside what was there.
    assert_eq!(desk.folders(), folders + 1);
    assert_eq!(workspace.artifact(&artifact.id, None).unwrap(), newer);
}

#[test]
fn finishing_after_current_moved_keeps_the_attempt_for_a_choice() {
    let (desk, mut workspace, artifact) = Desk::new();
    let id = desk.start(&mut workspace, &artifact).id;
    for screen in 1..=SCREENS {
        desk.add(&mut workspace, &id, screen).unwrap();
    }
    let newer = desk.revise(&mut workspace, &artifact, "by the person");

    let stale = finish(&mut workspace, &id).unwrap();

    assert_eq!(stale.status, ArtifactSaveStatus::Conflict);
    assert_eq!(workspace.artifact_history(&artifact.id).unwrap().len(), 4);
    assert_eq!(read(&workspace, &id).state, ArtifactAttemptState::Writing);
    let saved = workspace
        .finish_artifact_attempt(
            "apply",
            &id,
            ArtifactAttemptFinish {
                expected_version_id: Some(newer.current_version_id.clone()),
                ..ArtifactAttemptFinish::default()
            },
        )
        .unwrap();
    assert_eq!(saved.status, ArtifactSaveStatus::Saved);
    let version = &saved.artifact.version;
    assert_eq!(version.number, 6);
    // What the newer version changed is kept beside what the attempt wrote.
    assert!(version.members.contains(&newer.version.members[0]));
    assert_eq!(version.members.len(), SCREENS + 2);
}

#[test]
fn an_overtaken_attempt_can_become_a_separate_alternative() {
    let (desk, mut workspace, artifact) = Desk::new();
    let id = desk.start(&mut workspace, &artifact).id;
    for screen in 1..=SCREENS {
        desk.add(&mut workspace, &id, screen).unwrap();
    }
    let newer = desk.revise(&mut workspace, &artifact, "by the person");

    let saved = workspace
        .finish_artifact_attempt(
            "alternative",
            &id,
            ArtifactAttemptFinish {
                alternative: true,
                title: Some("Second try".into()),
                ..ArtifactAttemptFinish::default()
            },
        )
        .unwrap()
        .artifact;

    assert_eq!(
        (saved.title.as_str(), saved.version.number),
        ("Second try", 1)
    );
    assert_eq!(saved.alternative_of.as_ref(), Some(&artifact.id));
    assert_eq!(saved.version.members.len(), SCREENS + 1);
    assert_eq!(workspace.artifact(&artifact.id, None).unwrap(), newer);
}

#[test]
fn a_failed_finish_saved_apart_answers_the_same_request_again() {
    let (desk, mut workspace, artifact) = Desk::new();
    let id = desk.start(&mut workspace, &artifact).id;
    for screen in 1..=SCREENS {
        desk.add(&mut workspace, &id, screen).unwrap();
    }
    let database = Connection::open(desk.database()).unwrap();
    database
        .execute_batch(
            "CREATE TRIGGER disk_full BEFORE INSERT ON artifact_versions
             BEGIN SELECT RAISE(ABORT, 'disk is full'); END;",
        )
        .unwrap();
    assert!(finish(&mut workspace, &id).is_err());
    database.execute_batch("DROP TRIGGER disk_full").unwrap();

    let apart = ArtifactAttemptFinish {
        alternative: true,
        title: Some("Second try".into()),
        ..ArtifactAttemptFinish::default()
    };
    let saved = workspace
        .save_failed_artifact_attempt_as("apart", &id, apart.clone())
        .unwrap();
    assert_eq!(
        workspace
            .save_failed_artifact_attempt_as("apart", &id, apart.clone())
            .unwrap(),
        saved
    );
    assert!(
        workspace
            .save_failed_artifact_attempt_as("another", &id, apart)
            .is_err()
    );
}

#[test]
fn saving_a_failed_finish_again_says_when_current_moved_meanwhile() {
    let (desk, mut workspace, artifact) = Desk::new();
    let id = desk.start(&mut workspace, &artifact).id;
    for screen in 1..=SCREENS {
        desk.add(&mut workspace, &id, screen).unwrap();
    }
    let database = Connection::open(desk.database()).unwrap();
    database
        .execute_batch(
            "CREATE TRIGGER disk_full BEFORE INSERT ON artifact_versions
             BEGIN SELECT RAISE(ABORT, 'disk is full'); END;",
        )
        .unwrap();
    assert!(finish(&mut workspace, &id).is_err());
    database.execute_batch("DROP TRIGGER disk_full").unwrap();
    let newer = desk.revise(&mut workspace, &artifact, "by the person");

    let status = workspace.retry_artifact_attempt(&id).unwrap();

    assert_eq!(status, ArtifactSaveStatus::Conflict);
    assert_eq!(read(&workspace, &id).done, SCREENS as u32);
    assert_eq!(workspace.artifact(&artifact.id, None).unwrap(), newer);
}

#[test]
fn a_restored_workspace_keeps_the_screens_and_calls_the_attempt_unfinished() {
    let (desk, mut workspace, artifact) = Desk::new();
    let id = desk.eight(&mut workspace, &artifact);
    let backup = desk.dir.path().join("backup.sqlite3");
    workspace.backup(&backup).unwrap();
    let target = desk.dir.path().join("copy/workspace.sqlite3");
    fs::create_dir(target.parent().unwrap()).unwrap();

    Workspace::restore(&target, &backup).unwrap();

    let copy = Workspace::open(target).unwrap();
    let detail = copy.artifact_attempt(&id).unwrap();
    assert_eq!(detail.attempt.reason, Some(ArtifactAttemptReason::Restored));
    assert_eq!(detail.attempt.done, 8);
    assert!(detail.files.iter().all(|file| file.missing.is_none()));
    let (pages, session) = copy.open_artifact_attempt_html_preview(&id).unwrap();
    assert_eq!(pages.pages.len(), 8);
    assert_eq!(
        session.read(&copy, "s1.html").unwrap().bytes,
        b"<p>screen 1</p>"
    );
    assert!(session.read(&copy, "s9.html").is_err());
}

#[test]
fn a_working_copy_is_kept_in_backups_without_the_right_to_save_and_left_out_of_exports() {
    let (desk, mut workspace, artifact) = Desk::new();
    let id = desk.start(&mut workspace, &artifact).id;
    let scratchpad = desk.dir.path().join("scratchpad");
    let copy = workspace.fill_design_copy(&id, &scratchpad).unwrap();
    assert!(!workspace.design_copies_hold_unsaved_work(&scratchpad));
    fs::write(copy.folder.join("s1.html"), "<p>drawn in the copy</p>").unwrap();
    assert!(workspace.design_copies_hold_unsaved_work(&scratchpad));

    // As at the end of a turn.
    workspace.take_over_design_copies(&scratchpad);
    assert!(!workspace.design_copies_hold_unsaved_work(&scratchpad));
    assert_eq!(read(&workspace, &id).done, 1);

    // Sync and export hold no unfinished work.
    let export = workspace.export().unwrap().to_string();
    assert!(!export.contains(&id), "{export}");

    let backup = desk.dir.path().join("backup.sqlite3");
    workspace.backup(&backup).unwrap();
    let target = desk.dir.path().join("copy/workspace.sqlite3");
    fs::create_dir(target.parent().unwrap()).unwrap();
    Workspace::restore(&target, &backup).unwrap();
    let mut restored = Workspace::open(target).unwrap();
    let (_, session) = restored.open_artifact_attempt_html_preview(&id).unwrap();
    assert_eq!(
        session.read(&restored, "s1.html").unwrap().bytes,
        b"<p>drawn in the copy</p>"
    );
    assert!(finish(&mut restored, &id).is_err());
    assert_eq!(restored.artifact(&artifact.id, None).unwrap(), artifact);
}

#[test]
fn an_open_difference_counts_as_unsaved_and_shows_the_newest_saved_work() {
    let (desk, mut workspace, artifact) = Desk::new();
    let id = desk.start(&mut workspace, &artifact).id;
    let (first, second) = (
        desk.dir.path().join("first"),
        desk.dir.path().join("second"),
    );
    let one = workspace.fill_design_copy(&id, &first).unwrap().folder;
    let two = workspace.fill_design_copy(&id, &second).unwrap().folder;
    let mut draw = |folder: &Path, scratchpad: &Path, text: &str| {
        fs::write(folder.join("s1.html"), text).unwrap();
        workspace.take_over_design_copies(scratchpad);
    };
    draw(&one, &first, "first");
    draw(&two, &second, "second");
    draw(&one, &first, "first again");

    // As at the end of a turn, twice, with nothing done in between.
    workspace.take_over_design_copies(&second);
    workspace.take_over_design_copies(&second);

    assert_eq!(fs::read_to_string(two.join("s1.html")).unwrap(), "second");
    assert_eq!(
        fs::read_to_string(two.join("s1.html.saved")).unwrap(),
        "first again"
    );
    assert!(workspace.design_copies_hold_unsaved_work(&second));
    let (_, preview) = workspace.open_artifact_attempt_html_preview(&id).unwrap();
    assert_eq!(
        preview.read(&workspace, "s1.html").unwrap().bytes,
        b"first again"
    );
}

#[test]
fn a_bad_screen_in_the_working_copys_list_drops_no_handed_over_screen() {
    let (desk, mut workspace, artifact) = Desk::new();
    let id = desk.start(&mut workspace, &artifact).id;
    desk.add(&mut workspace, &id, 1).unwrap();
    let scratchpad = desk.dir.path().join("scratch");
    let folder = workspace.fill_design_copy(&id, &scratchpad).unwrap().folder;
    let list = folder.join("ticketd-design.json");
    let broken = fs::read_to_string(&list)
        .unwrap()
        .replace(r#""title":"Screen 1","#, "");
    fs::write(&list, broken).unwrap();

    let copy = workspace
        .take_over_design_copy(&id, &scratchpad, &[])
        .unwrap();

    assert_eq!(copy.skipped.len(), 1, "{:?}", copy.skipped);
    assert_eq!(copy.skipped[0].name, "ticketd-design.json");
    let attempt = read(&workspace, &id);
    assert_eq!((attempt.planned, attempt.done), (SCREENS as u32, 1));
}

#[test]
fn the_library_lists_an_attempt_by_the_query_its_artifact_matches() {
    let (desk, mut workspace, artifact) = Desk::new();
    let id = desk.eight(&mut workspace, &artifact);
    let listed = |workspace: &Workspace, text: &str, author: Option<&str>| {
        workspace
            .artifact_library_attempts(&ArtifactLibraryQuery {
                text: text.into(),
                author: author.map(str::to_owned),
                ..ArtifactLibraryQuery::default()
            })
            .unwrap()
    };

    let found = listed(&workspace, "checkout", Some("designer"));
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].attempt.id, id);
    assert_eq!(found[0].entry.as_ref().unwrap().id, artifact.id);
    assert!(listed(&workspace, "lookbook", None).is_empty());
}

#[test]
fn several_files_without_a_first_one_are_finished_by_naming_it() {
    let (desk, mut workspace, _) = Desk::new();
    let id = workspace
        .start_artifact_attempt(
            "report",
            NewArtifactAttempt {
                target: ArtifactAttemptTarget::New {
                    title: "Report".into(),
                    summary: None,
                    artifact_type: ArtifactType::File,
                },
                design: None,
                unit: None,
                total: None,
                primary: None,
                note: None,
                agent: None,
            },
        )
        .unwrap()
        .id;
    workspace
        .add_artifact_attempt_part(
            &id,
            ArtifactAttemptAdd {
                screen: None,
                members: vec![
                    member(&desk.file("report.txt", "words")),
                    member(&desk.file("notes.txt", "more")),
                ],
                done: None,
            },
        )
        .unwrap();

    assert!(finish(&mut workspace, &id).is_err());
    let saved = workspace
        .finish_artifact_attempt(
            "named",
            &id,
            ArtifactAttemptFinish {
                primary: Some("report.txt".into()),
                ..ArtifactAttemptFinish::default()
            },
        )
        .unwrap();
    assert_eq!(saved.artifact.version.primary, "report.txt");
}

#[test]
fn unfinished_work_and_a_newer_version_are_combined_and_saved_as_seen() {
    let (desk, mut workspace, artifact) = Desk::new();
    let id = desk.start(&mut workspace, &artifact).id;
    for screen in 1..=SCREENS {
        desk.add(&mut workspace, &id, screen).unwrap();
    }
    let newer = desk.revise(&mut workspace, &artifact, "by the person");

    // The work replaced the cover, and the newer version changed it: one choice.
    let open = workspace
        .combine_artifact_attempt(&id, &Default::default())
        .unwrap();
    assert_eq!(open.choices.len(), 1);
    assert_eq!(
        (open.current_number, open.starting_number),
        (newer.version.number, 3)
    );
    let save = |candidate: &ticketd_core::ArtifactCombined, decisions| ArtifactAttemptFinish {
        expected_version_id: Some(candidate.current_version_id.clone()),
        combined: Some(ticketd_core::ArtifactCombinedSave {
            candidate: candidate.candidate.clone(),
            decisions,
        }),
        ..ArtifactAttemptFinish::default()
    };
    let refused = workspace.finish_artifact_attempt("early", &id, save(&open, Default::default()));
    assert!(refused.unwrap_err().to_string().contains("choose one side"));

    let decisions: std::collections::BTreeMap<_, _> = [(
        open.choices[0].id.clone(),
        ticketd_core::CombineSide::Theirs,
    )]
    .into();
    let chosen = workspace.combine_artifact_attempt(&id, &decisions).unwrap();
    // A second review can replace the shared files between choosing and opening.
    let other = [(open.choices[0].id.clone(), ticketd_core::CombineSide::Yours)].into();
    let changed = workspace.combine_artifact_attempt(&id, &other).unwrap();
    assert_ne!(changed.candidate, chosen.candidate);
    assert!(
        workspace
            .open_artifact_combined_html_preview(&id, &chosen.candidate)
            .is_err()
    );
    let restored = workspace.combine_artifact_attempt(&id, &decisions).unwrap();
    assert_eq!(restored.candidate, chosen.candidate);
    let (_, preview) = workspace
        .open_artifact_combined_html_preview(&id, &chosen.candidate)
        .unwrap();
    assert_eq!(
        preview.read(&workspace, "cover.html").unwrap().bytes,
        b"by the person"
    );

    // Current moves again: nothing is saved, and the decision still fits or reopens.
    let newest = desk.revise(&mut workspace, &newer, "by the person again");
    let stale = workspace
        .finish_artifact_attempt("late", &id, save(&chosen, decisions))
        .unwrap();
    assert_eq!(stale.status, ArtifactSaveStatus::Conflict);
    let reopened = workspace
        .combine_artifact_attempt(&id, &Default::default())
        .unwrap();
    assert_eq!(reopened.current_version_id, newest.current_version_id);
    assert_ne!(reopened.choices[0].id, open.choices[0].id);
    let decisions: std::collections::BTreeMap<_, _> = [(
        reopened.choices[0].id.clone(),
        ticketd_core::CombineSide::Theirs,
    )]
    .into();
    let seen = workspace.combine_artifact_attempt(&id, &decisions).unwrap();

    let saved = workspace
        .finish_artifact_attempt("save", &id, save(&seen, decisions.clone()))
        .unwrap();
    assert_eq!(saved.status, ArtifactSaveStatus::Saved);
    assert_eq!(saved.artifact.version.members.len(), SCREENS + 2);
    assert!(
        saved
            .artifact
            .version
            .members
            .contains(&newest.version.members[0])
    );
    // A lost reply is answered again, without a second version.
    let again = workspace
        .finish_artifact_attempt("save", &id, save(&seen, decisions))
        .unwrap();
    assert_eq!(again, saved);
    assert_eq!(workspace.artifact_history(&artifact.id).unwrap().len(), 6);
    assert!(workspace.artifact_attempts(None).unwrap().is_empty());
}

#[test]
fn a_combined_screen_that_one_side_has_as_it_is_is_named_with_that_side() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let page = |name: &str, contents: &str| {
        let path = dir.path().join(name);
        fs::write(&path, contents).unwrap();
        member(&path)
    };
    let list = r#"{"screens":[
        {"id":"bag","title":"Bag","size":{"width":390,"height":844},"file":"bag.html"},
        {"id":"pay","title":"Pay","size":{"width":390,"height":844},"file":"pay.html"}]}"#;
    let saved = workspace
        .save_artifact(
            "save",
            NewArtifact {
                title: "Checkout".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members: vec![
                    page("ticketd-design.json", list),
                    page("bag.html", "bag"),
                    page("pay.html", "pay"),
                ],
                primary: Some("bag.html".into()),
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap();
    let id = workspace
        .start_artifact_attempt(
            "attempt",
            NewArtifactAttempt {
                target: ArtifactAttemptTarget::Artifact {
                    artifact_id: saved.id.clone(),
                    expected_version_id: None,
                },
                design: Some(dir.path().join("ticketd-design.json")),
                unit: None,
                total: None,
                primary: None,
                note: None,
                agent: None,
            },
        )
        .unwrap()
        .id;
    // The work holds both screens and changed one of them.
    for (screen, contents) in [("bag", "bag of the Agent"), ("pay", "pay")] {
        workspace
            .add_artifact_attempt_part(
                &id,
                ArtifactAttemptAdd {
                    screen: Some(screen.into()),
                    members: vec![page(&format!("{screen}.html"), contents)],
                    done: None,
                },
            )
            .unwrap();
    }
    workspace
        .revise_artifact(
            "newer",
            &saved.id,
            ArtifactRevision {
                expected_version_id: saved.version.id.clone(),
                members: vec![
                    page("ticketd-design.json", list),
                    page("bag.html", "bag"),
                    page("pay.html", "pay of the person"),
                ],
                primary: Some("bag.html".into()),
                agent: None,
                note: None,
            },
        )
        .unwrap();

    let combined = workspace
        .combine_artifact_attempt(&id, &Default::default())
        .unwrap();

    assert_eq!(
        combined.whole,
        [
            ("bag".to_owned(), ticketd_core::CombineSide::Yours),
            ("pay".to_owned(), ticketd_core::CombineSide::Theirs),
        ]
        .into()
    );
}

#[test]
fn a_picture_of_unfinished_work_is_held_only_while_the_work_and_its_files_are_there() {
    let (desk, mut workspace, artifact) = Desk::new();
    let id = desk.eight(&mut workspace, &artifact);
    let (_, session) = workspace.open_design_look_preview(&id).unwrap();
    assert_eq!(
        session.while_unchanged(&workspace, || "held").unwrap(),
        Some("held")
    );
    assert!(!session.lost_a_file(&workspace));

    let attempt = read(&workspace, &id);
    assert_eq!(attempt.id, id);
    workspace.discard_artifact_attempt(&id).unwrap();

    assert_eq!(
        session.while_unchanged(&workspace, || "held").unwrap(),
        None
    );
}
