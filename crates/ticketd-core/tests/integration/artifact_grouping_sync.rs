//! Groupings of older Files through Workspace sync, and the Artifact deletion that
//! undoing one causes: every desktop ends the same, deliberate work wins over an undo,
//! and no File or stored payload is touched.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // Setup that fails must fail the test.

use std::{collections::BTreeMap, path::Path};

use ticketd_core::s3::S3Remote;
use ticketd_core::sync::remote::*;
use ticketd_core::sync::{AttachmentDownload, S3Binding};
use ticketd_core::{
    ArtifactAttemptTarget, ArtifactEdit, ArtifactGroupingPlan, ArtifactLibraryQuery,
    ArtifactLibraryView, ArtifactOwner, ArtifactPin, ArtifactRevision, ArtifactSource,
    ArtifactSuggestionScope, ArtifactType, NewArtifact, NewArtifactAttempt, NewArtifactMember,
    TicketPatch, UndoStatus, Workspace,
};

use crate::support::s3_sim;
use crate::support::s3_sim::{FakeCredentials, S3Sim};

/// A desktop that groups and undoes, one that works offline, and a third that only reads.
struct World<'a> {
    directory: tempfile::TempDir,
    remote: &'a dyn RemoteStorage,
    connect: &'a dyn Fn(&mut Workspace),
    desks: Vec<Workspace>,
    ticket: String,
}

const A: usize = 0;
const B: usize = 1;
const C: usize = 2;

impl<'a> World<'a> {
    fn new(remote: &'a dyn RemoteStorage, connect: &'a dyn Fn(&mut Workspace)) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let mut world = Self {
            directory,
            remote,
            connect,
            desks: Vec::new(),
            ticket: String::new(),
        };
        let mut a = world.desk("Desk A");
        a.sync_upload_workspace(remote, "Groupings").unwrap();
        world.ticket = a.create_ticket("Checkout").unwrap().reference;
        for (name, contents) in [("pay.txt", "one"), ("pay-v2.txt", "two")] {
            let file = a
                .import_attachment_bytes(name, name, contents.as_bytes(), |_, _| true)
                .unwrap();
            a.set_ticket_attachment(&world.ticket, &file.id, true)
                .unwrap();
        }
        world.desks.push(a);
        world.sync(A);
        world.join("Desk B");
        world.join("Desk C");
        world
    }

    fn desk(&self, name: &str) -> Workspace {
        let mut workspace = Workspace::open(self.directory.path().join(name)).unwrap();
        workspace
            .set_sync_settings(name, 60, AttachmentDownload::Automatic)
            .unwrap();
        (self.connect)(&mut workspace);
        workspace
    }

    /// A desktop that replaces its Workspace with the stored one.
    fn join(&mut self, name: &str) -> usize {
        let folder = self.remote.folders().unwrap().remove(0).id;
        let (desk, _) = self
            .desk(name)
            .sync_download_workspace(self.remote, &folder)
            .unwrap();
        self.desks.push(desk);
        let index = self.desks.len() - 1;
        self.sync(index);
        index
    }

    fn sync(&mut self, desk: usize) {
        let status = self.desks[desk].sync_now(self.remote).unwrap();
        assert_eq!(status.recovery, None, "{:?}", status.recovery_message);
        assert_eq!(self.desks[desk].sync_notices().unwrap(), []);
        assert_eq!(self.desks[desk].sync_conflicts().unwrap(), []);
    }

    /// Enough runs for every fact to reach every desktop.
    fn settle(&mut self) {
        for _ in 0..3 {
            for desk in 0..self.desks.len() {
                self.sync(desk);
            }
        }
        for desk in &self.desks {
            assert_eq!(desk.dirty_records().unwrap(), []);
        }
    }

    /// Group the ticket's two Files on `desk`, returning the grouping and Artifact.
    fn group(&mut self, desk: usize) -> (String, String) {
        let desk = &mut self.desks[desk];
        let proposals = desk
            .suggest_artifact_groups(&ArtifactSuggestionScope::Workspace)
            .unwrap()
            .proposals;
        let result = desk
            .confirm_artifact_groups(
                &uuid::Uuid::new_v4().to_string(),
                ArtifactGroupingPlan { proposals },
                None,
            )
            .unwrap();
        let id = result.groups[0].artifact_id.clone().unwrap();
        (result.grouping_id.unwrap(), id)
    }

    fn undo(&mut self, desk: usize, grouping: &str) -> UndoStatus {
        self.desks[desk]
            .undo_artifact_grouping(grouping)
            .unwrap()
            .artifacts[0]
            .status
    }

    /// Every File with its history and contents.
    fn files(&self, desk: usize) -> BTreeMap<String, Vec<(String, String)>> {
        let desk = &self.desks[desk];
        desk.ticket_attachments(&self.ticket)
            .unwrap()
            .into_iter()
            .map(|file| {
                let history = desk
                    .attachment_history(&file.id)
                    .unwrap()
                    .into_iter()
                    .map(|revision| {
                        let path = desk
                            .attachment_revision_path(&file.id, &revision.id)
                            .unwrap();
                        (revision.id, std::fs::read_to_string(path).unwrap())
                    })
                    .collect();
                (file.id, history)
            })
            .collect()
    }

    fn present(&self, desk: usize, artifact: &str) -> bool {
        let found = self.desks[desk].artifact(artifact, None).is_ok();
        // An archived one is listed too, in its own view.
        let listed = [ArtifactLibraryView::All, ArtifactLibraryView::Archived]
            .into_iter()
            .any(|view| {
                let query = ArtifactLibraryQuery {
                    view,
                    limit: 100,
                    ..ArtifactLibraryQuery::default()
                };
                let page = self.desks[desk].artifact_library(&query).unwrap();
                page.entries.iter().any(|entry| entry.id == artifact)
            });
        assert_eq!(found, listed);
        found
    }

    fn all_present(&self, artifact: &str) -> Vec<bool> {
        (0..self.desks.len())
            .map(|desk| self.present(desk, artifact))
            .collect()
    }

    /// The grouping as each desktop lists it: (undone, kept).
    fn listed(&self, desk: usize, grouping: &str) -> (bool, bool) {
        let item = self.desks[desk]
            .artifact_groupings()
            .unwrap()
            .into_iter()
            .find(|found| found.id == grouping)
            .expect("the grouping is listed")
            .artifacts
            .remove(0);
        (item.undone_at.is_some(), item.kept)
    }

    fn written(&self, name: &str) -> NewArtifactMember {
        let path = self.directory.path().join(name);
        std::fs::write(&path, name).unwrap();
        NewArtifactMember {
            name: Some(name.into()),
            role: "notes".into(),
            source: ArtifactSource::Path(path),
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Work {
    Revise,
    Link,
    Pin,
    TextLink,
    Accept,
    Edit,
    Tag,
    Alternative,
    Release,
    Archive,
    Favorite,
    /// Never synced itself: only this desktop knows its next version is on the way.
    Attempt,
}

fn work(world: &mut World<'_>, desk: usize, artifact: &str, kind: Work) {
    let ticket = world.ticket.clone();
    let owner = ArtifactOwner::Ticket(ticket.clone());
    let member = world.written("note.txt");
    let workspace = &mut world.desks[desk];
    let current = workspace.artifact(artifact, None).unwrap();
    match kind {
        Work::Revise => {
            workspace
                .revise_artifact(
                    "revise",
                    artifact,
                    ArtifactRevision {
                        expected_version_id: current.version.id,
                        members: vec![member],
                        primary: Some("note.txt".into()),
                        agent: None,
                        note: None,
                    },
                )
                .unwrap();
        }
        Work::Link => {
            workspace
                .link_artifact(artifact, &owner, &ArtifactPin::Default, None)
                .unwrap();
        }
        Work::Pin => {
            workspace
                .link_artifact(artifact, &owner, &ArtifactPin::Current, None)
                .unwrap();
        }
        Work::TextLink => {
            let uri = workspace
                .artifact_uri(artifact, &ArtifactPin::Default)
                .unwrap();
            workspace
                .change_ticket(
                    &ticket,
                    TicketPatch {
                        body: Some(format!("[pay]({uri})")),
                        ..Default::default()
                    },
                )
                .unwrap();
        }
        Work::Accept => {
            workspace
                .accept_artifact("accept", artifact, &current.version.id, None)
                .unwrap();
        }
        Work::Edit => {
            workspace
                .edit_artifact(
                    artifact,
                    ArtifactEdit {
                        summary: Some("kept".into()),
                        ..Default::default()
                    },
                )
                .unwrap();
        }
        Work::Tag => {
            workspace
                .edit_artifact(
                    artifact,
                    ArtifactEdit {
                        add_tags: vec!["keeper".into()],
                        ..Default::default()
                    },
                )
                .unwrap();
        }
        Work::Release => {
            // The grouped history's first version is neither current nor protected.
            let first = workspace.artifact_history(artifact).unwrap()[0].id.clone();
            workspace
                .release_artifact_versions("release", artifact, &[first], None)
                .unwrap();
        }
        Work::Archive => {
            workspace.set_artifact_archived(artifact, true).unwrap();
        }
        Work::Favorite => {
            workspace.set_artifact_favorite(artifact, true).unwrap();
        }
        Work::Attempt => {
            workspace
                .start_artifact_attempt(
                    "attempt",
                    NewArtifactAttempt {
                        target: ArtifactAttemptTarget::Artifact {
                            artifact_id: artifact.into(),
                            expected_version_id: None,
                        },
                        design: None,
                        unit: None,
                        total: None,
                        primary: None,
                        note: None,
                        agent: None,
                    },
                )
                .unwrap();
        }
        Work::Alternative => {
            workspace
                .save_artifact(
                    "alternative",
                    NewArtifact {
                        title: "Another".into(),
                        summary: None,
                        artifact_type: ArtifactType::File,
                        members: vec![member],
                        primary: None,
                        agent: None,
                        alternative_of: Some(ticketd_core::ArtifactStart {
                            artifact_id: artifact.into(),
                            version_id: current.version.id,
                        }),
                        note: None,
                    },
                )
                .unwrap();
        }
    }
}

/// A groups, everyone syncs, then A undoes while B works offline, and they sync in
/// either order.
fn undo_against_offline_work(
    remote: &dyn RemoteStorage,
    connect: &dyn Fn(&mut Workspace),
    kind: Work,
    undo_first: bool,
) {
    let mut world = World::new(remote, connect);
    let (grouping, artifact) = world.group(A);
    world.settle();
    let files = world.files(A);

    work(&mut world, B, &artifact, kind);
    assert_eq!(world.undo(A, &grouping), UndoStatus::Removed);
    assert!(!world.present(A, &artifact));
    if undo_first {
        world.sync(A);
        world.sync(B);
    } else {
        world.sync(B);
        world.sync(A);
    }
    world.settle();

    let context = format!("{kind:?}, undo first: {undo_first}");
    assert_eq!(world.all_present(&artifact), [true; 3], "{context}");
    let kept = world.desks[B].artifact(&artifact, None).unwrap();
    for desk in [A, B, C] {
        assert_eq!(
            world.desks[desk].artifact(&artifact, None).unwrap(),
            kept,
            "{context}"
        );
        assert_eq!(world.listed(desk, &grouping), (false, true), "{context}");
        assert_eq!(world.files(desk), files, "{context}");
        if matches!(kind, Work::Release) {
            // Released everywhere, though the Files still hold those bytes.
            let history = world.desks[desk].artifact_history(&artifact).unwrap();
            assert!(history[0].released.is_some(), "{context}");
        }
    }
}

/// Undoing removes it everywhere when nobody worked on it, and it stays removed.
fn group_and_undo_travel(remote: &dyn RemoteStorage, connect: &dyn Fn(&mut Workspace)) {
    let mut world = World::new(remote, connect);
    let (grouping, artifact) = world.group(A);
    world.settle();
    let files = world.files(A);
    assert_eq!(world.all_present(&artifact), [true; 3]);
    for desk in [B, C] {
        assert_eq!(world.listed(desk, &grouping), (false, false));
    }

    // Another desktop undoes it.
    assert_eq!(world.undo(B, &grouping), UndoStatus::Removed);
    assert_eq!(world.undo(B, &grouping), UndoStatus::AlreadyRemoved);
    world.settle();
    assert_eq!(world.all_present(&artifact), [false; 3]);
    let late = world.join("Desk D");
    world.settle();
    assert_eq!(world.all_present(&artifact), [false; 4]);
    for desk in [A, B, C, late] {
        assert_eq!(world.listed(desk, &grouping), (true, false));
        assert_eq!(world.files(desk), files);
        assert_eq!(world.undo(desk, &grouping), UndoStatus::AlreadyRemoved);
    }
}

fn fake(run: impl Fn(&dyn RemoteStorage, &dyn Fn(&mut Workspace))) {
    let remote = FakeRemote::new();
    run(&remote, &|workspace| {
        workspace
            .sync_connect("connection-1", "person@example.com")
            .unwrap();
    });
}

fn s3(run: impl Fn(&dyn RemoteStorage, &dyn Fn(&mut Workspace))) {
    let sim = S3Sim::default();
    let credentials = FakeCredentials::default();
    let remote = S3Remote::new(s3_sim::target(), "ticketd/", &credentials, &sim).unwrap();
    let target = s3_sim::target();
    let binding = S3Binding {
        bucket: target.bucket().into(),
        prefix: "ticketd/".into(),
        profile: "test".into(),
        aws_cli_path: None,
        endpoint: Some(target.endpoint().unwrap_or_default().to_owned()),
    };
    run(&remote, &|workspace| {
        workspace
            .sync_connect_s3(&binding, "arn:aws:iam::123456789012:user/ticketd")
            .unwrap();
    });
}

#[test]
fn a_grouping_and_its_undo_reach_every_desktop() {
    fake(group_and_undo_travel);
}

#[test]
fn a_grouping_and_its_undo_reach_every_desktop_through_s3() {
    s3(group_and_undo_travel);
}

/// One test for each kind of work: together they take minutes on a slow computer.
macro_rules! offline_work_wins_over_an_undo_in_either_order {
    ($($name:ident: $kind:ident,)*) => {
        mod offline_work_wins_over_an_undo_in_either_order {
            use super::*;
            $(
                #[test]
                fn $name() {
                    for undo_first in [false, true] {
                        fake(|remote, connect| {
                            undo_against_offline_work(remote, connect, Work::$kind, undo_first);
                        });
                    }
                }
            )*
        }
    };
}

offline_work_wins_over_an_undo_in_either_order! {
    revise: Revise,
    link: Link,
    pin: Pin,
    text_link: TextLink,
    accept: Accept,
    edit: Edit,
    tag: Tag,
    alternative: Alternative,
    release: Release,
    archive: Archive,
    favorite: Favorite,
    attempt: Attempt,
}

#[test]
fn offline_work_wins_over_an_undo_through_s3() {
    for kind in [Work::Revise, Work::TextLink, Work::Accept, Work::Release] {
        for undo_first in [false, true] {
            s3(|remote, connect| undo_against_offline_work(remote, connect, kind, undo_first));
        }
    }
}

/// Both desktops confirm the same suggestion offline.
fn confirmed_twice(remote: &dyn RemoteStorage, connect: &dyn Fn(&mut Workspace)) {
    let mut world = World::new(remote, connect);
    let (first, artifact) = world.group(A);
    let (second, same) = world.group(B);
    assert_eq!(artifact, same);
    world.settle();
    for desk in [A, B, C] {
        assert_eq!(world.desks[desk].artifacts(10, 0).unwrap().len(), 1);
        assert_eq!(
            world.desks[desk].artifact(&artifact, None).unwrap(),
            world.desks[A].artifact(&artifact, None).unwrap()
        );
    }
    // Undone once, having seen both confirmations, it is gone.
    assert_eq!(world.undo(C, &first), UndoStatus::Removed);
    world.settle();
    assert_eq!(world.all_present(&artifact), [false; 3]);
    for desk in [A, B, C] {
        assert_eq!(world.listed(desk, &first), (true, false));
        assert_eq!(world.listed(desk, &second), (true, false));
    }
}

#[test]
fn the_same_grouping_confirmed_on_two_desktops_is_one_artifact() {
    fake(confirmed_twice);
}

#[test]
fn the_same_grouping_confirmed_on_two_desktops_is_one_artifact_through_s3() {
    s3(confirmed_twice);
}

#[test]
fn an_undo_on_two_desktops_is_one_result() {
    fake(|remote, connect| {
        let mut world = World::new(remote, connect);
        let (grouping, artifact) = world.group(A);
        world.settle();
        assert_eq!(world.undo(A, &grouping), UndoStatus::Removed);
        assert_eq!(world.undo(B, &grouping), UndoStatus::Removed);
        world.settle();
        assert_eq!(world.all_present(&artifact), [false; 3]);
    });
}

#[test]
fn a_confirmation_the_undo_never_saw_keeps_the_artifact() {
    fake(|remote, connect| {
        let mut world = World::new(remote, connect);
        let (first, artifact) = world.group(A);
        let (second, _) = world.group(B);
        assert_eq!(world.undo(A, &first), UndoStatus::Removed);
        world.settle();
        assert_eq!(world.all_present(&artifact), [true; 3]);
        for desk in [A, B, C] {
            assert_eq!(world.listed(desk, &first), (false, true));
            assert_eq!(world.listed(desk, &second), (false, false));
        }
    });
}

#[test]
fn a_grouping_made_again_after_its_undo_returns_the_same_artifact() {
    fake(|remote, connect| {
        let mut world = World::new(remote, connect);
        let (first, artifact) = world.group(A);
        world.settle();
        assert_eq!(world.undo(A, &first), UndoStatus::Removed);
        world.settle();
        let (second, again) = world.group(B);
        assert_eq!(again, artifact);
        world.settle();
        assert_eq!(world.all_present(&artifact), [true; 3]);
        for desk in [A, B, C] {
            // The first was undone and its Artifact is here again.
            assert_eq!(world.listed(desk, &first), (false, true));
            assert_eq!(world.listed(desk, &second), (false, false));
        }
        assert_eq!(world.undo(C, &second), UndoStatus::Removed);
        world.settle();
        assert_eq!(world.all_present(&artifact), [false; 3]);
    });
}

#[test]
fn a_kept_artifact_stays_after_the_work_is_taken_back_until_undone_again() {
    fake(|remote, connect| {
        let mut world = World::new(remote, connect);
        let (grouping, artifact) = world.group(A);
        world.settle();
        work(&mut world, B, &artifact, Work::Link);
        assert_eq!(world.undo(A, &grouping), UndoStatus::Removed);
        world.settle();
        assert_eq!(world.all_present(&artifact), [true; 3]);

        let owner = ArtifactOwner::Ticket(world.ticket.clone());
        world.desks[B]
            .unlink_artifact(&artifact, &owner, None)
            .unwrap();
        world.settle();
        assert_eq!(world.all_present(&artifact), [true; 3]);
        assert_eq!(world.undo(A, &grouping), UndoStatus::Removed);
        world.settle();
        assert_eq!(world.all_present(&artifact), [false; 3]);
    });
}

#[test]
fn an_interrupted_undo_upload_finishes_on_the_next_run() {
    let remote = FakeRemote::new();
    let connect = |workspace: &mut Workspace| {
        workspace
            .sync_connect("connection-1", "person@example.com")
            .unwrap();
    };
    let mut world = World::new(&remote, &connect);
    let (grouping, artifact) = world.group(A);
    world.settle();
    assert_eq!(world.undo(A, &grouping), UndoStatus::Removed);
    remote.fail(RemoteOp::Write, 1, RemoteError::Other("offline".into()));
    let _ = world.desks[A].sync_now(&remote);
    assert!(!world.present(A, &artifact));
    assert_ne!(world.desks[A].dirty_records().unwrap(), []);
    // A lost response after the write was stored.
    remote.drop_write(1, RemoteError::Other("offline".into()));
    let _ = world.desks[A].sync_now(&remote);
    world.settle();
    assert_eq!(world.all_present(&artifact), [false; 3]);
}

#[test]
fn a_grouping_undone_before_it_was_ever_stored_still_travels() {
    fake(|remote, connect| {
        let mut world = World::new(remote, connect);
        let (grouping, artifact) = world.group(A);
        assert_eq!(world.undo(A, &grouping), UndoStatus::Removed);
        world.settle();
        assert_eq!(world.all_present(&artifact), [false; 3]);
        for desk in [B, C] {
            assert_eq!(world.listed(desk, &grouping), (true, false));
        }
    });
}

fn restore(directory: &Path, backup: &Path, workspace: &mut Workspace) -> Workspace {
    workspace.backup(backup).unwrap();
    let restored = directory.join("restored.sqlite3");
    drop(Workspace::open(&restored).unwrap());
    Workspace::restore(&restored, backup).unwrap();
    Workspace::open(restored).unwrap()
}

#[test]
fn a_restored_backup_keeps_the_grouping_and_its_undo() {
    fake(|remote, connect| {
        let mut world = World::new(remote, connect);
        let (grouping, artifact) = world.group(A);
        world.settle();
        let before = world.directory.path().join("before.ticketd-backup");
        world.desks[A].backup(&before).unwrap();
        assert_eq!(world.undo(A, &grouping), UndoStatus::Removed);
        world.settle();

        // A backup made after the undo holds it.
        let after = world.directory.path().join("after.ticketd-backup");
        let after = restore(world.directory.path(), &after, &mut world.desks[A]);
        assert!(after.artifact(&artifact, None).is_err());
        assert!(
            after.artifact_groupings().unwrap()[0].artifacts[0]
                .undone_at
                .is_some()
        );

        // One made before it cannot reverse it.
        let path = world.directory.path().join("older.sqlite3");
        drop(Workspace::open(&path).unwrap());
        Workspace::restore(&path, &before).unwrap();
        let mut older = Workspace::open(path).unwrap();
        assert!(older.artifact(&artifact, None).is_ok());
        older
            .set_sync_settings("Older", 60, AttachmentDownload::Automatic)
            .unwrap();
        connect(&mut older);
        let folder = remote.folders().unwrap().remove(0).id;
        let (older, _) = older.sync_download_workspace(remote, &folder).unwrap();
        world.desks.push(older);
        world.settle();
        assert_eq!(world.all_present(&artifact), [false; 4]);
    });
}
