//! One contract for every remote file storage: the in-memory fake, the Google Drive adapter
//! and the S3 adapter, each on its controlled transport, must behave alike.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // Test helpers fail the test.
use std::io::Cursor;
use std::sync::Mutex;

use ticketd_core::drive::DriveRemote;
use ticketd_core::s3::{S3Remote, S3Target};
use ticketd_core::sync::remote::*;
use ticketd_core::sync::{AttachmentDownload, S3Binding};
use ticketd_core::{
    ActivityFeedEntry, ChatInteractionKind, ChatObservation, ChatOwner, ChatSubmissionIntent,
    ChatToolState, EvidenceInput, EvidenceKind, NewChat, Status, TicketPatch, TicketWorkAction,
    Workspace,
};

use crate::support::drive_sim::{DriveSim, Vault};
use crate::support::s3_live;
use crate::support::s3_sim;
use crate::support::s3_sim::{FakeCredentials, S3Sim};

// Both live cases share the test bucket and its loopback service.
static LIVE_S3: Mutex<()> = Mutex::new(());

/// What a storage calls a file it was given the readable name `name` for. Drive and the fake
/// keep it; S3's listings cannot return it, so S3 names a file after its key.
type Naming = fn(&RemoteKey, &str) -> String;

fn readable(_: &RemoteKey, name: &str) -> String {
    name.to_owned()
}

fn from_key(key: &RemoteKey, _: &str) -> String {
    format!("{}.md", key.id)
}

fn put(
    remote: &dyn RemoteStorage,
    folder: &str,
    key: &RemoteKey,
    name: &str,
    expected: Option<&str>,
    bytes: &[u8],
) -> Result<RemoteFile, RemoteError> {
    remote.write(folder, key, name, expected, &mut Cursor::new(bytes))
}

fn get(remote: &dyn RemoteStorage, folder: &str, key: &RemoteKey, version: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    remote.download(folder, key, version, &mut bytes).unwrap();
    bytes
}

fn new_folder(remote: &dyn RemoteStorage, name: &str) -> String {
    let folder = uuid::Uuid::new_v4().to_string();
    remote.ensure_folder(&folder, name).unwrap();
    folder
}

fn ticket() -> RemoteKey {
    RemoteKey::new(RemoteKind::Ticket, uuid::Uuid::new_v4().to_string())
}

fn folders_are_found_created_once_and_required(a: &dyn RemoteStorage, b: &dyn RemoteStorage) {
    let folder = uuid::Uuid::new_v4().to_string();
    assert_eq!(a.list(&folder), Err(RemoteError::FolderMissing));
    assert_eq!(
        put(a, &folder, &ticket(), "T-KQ1 A.md", None, b"a"),
        Err(RemoteError::FolderMissing)
    );
    a.ensure_folder(&folder, "ticketd Home").unwrap();
    b.ensure_folder(&folder, "ticketd Other name").unwrap();
    let found: Vec<RemoteFolder> = b
        .folders()
        .unwrap()
        .into_iter()
        .filter(|f| f.id == folder)
        .collect();
    assert_eq!(
        found,
        [RemoteFolder {
            id: folder.clone(),
            name: "ticketd Home".into()
        }]
    );
    assert_eq!(a.list(&folder), Ok(vec![]));
}

fn a_created_file_is_listed_and_downloaded_by_another_device(
    a: &dyn RemoteStorage,
    b: &dyn RemoteStorage,
    named: Naming,
) {
    let folder = new_folder(a, "Transfer");
    let key = ticket();
    let created = put(a, &folder, &key, "T-KQ1 Fix login.md", None, b"# Fix login").unwrap();
    assert_eq!(created.key, key);
    assert_eq!(created.name, named(&key, "T-KQ1 Fix login.md"));
    assert_eq!(created.size, 11);
    assert_eq!(b.list(&folder).unwrap(), std::slice::from_ref(&created));
    assert_eq!(get(b, &folder, &key, &created.version), b"# Fix login");
}

fn a_repeated_create_never_duplicates(a: &dyn RemoteStorage, b: &dyn RemoteStorage) {
    let folder = new_folder(a, "Idempotent create");
    let key = ticket();
    let created = put(a, &folder, &key, "T-KQ1.md", None, b"same").unwrap();
    assert_eq!(
        put(b, &folder, &key, "T-KQ1.md", None, b"same"),
        Ok(created.clone())
    );
    assert_eq!(
        put(b, &folder, &key, "T-KQ1.md", None, b"different"),
        Err(RemoteError::PreconditionFailed {
            current: Some(Box::new(created.clone()))
        })
    );
    assert_eq!(a.list(&folder).unwrap(), [created]);
}

fn an_update_applies_only_to_the_version_last_synced(
    a: &dyn RemoteStorage,
    b: &dyn RemoteStorage,
    named: Naming,
) {
    let folder = new_folder(a, "Precondition");
    let key = ticket();
    let first = put(a, &folder, &key, "T-KQ1 Old.md", None, b"one").unwrap();
    let second = put(
        a,
        &folder,
        &key,
        "T-KQ1 New.md",
        Some(&first.version),
        b"two",
    )
    .unwrap();
    assert_ne!(second.version, first.version);
    assert_eq!(second.name, named(&key, "T-KQ1 New.md"));
    assert_eq!(
        put(
            b,
            &folder,
            &key,
            "T-KQ1 B.md",
            Some(&first.version),
            b"three"
        ),
        Err(RemoteError::PreconditionFailed {
            current: Some(Box::new(second.clone()))
        })
    );
    // A write repeated after its response was lost has already been applied.
    assert_eq!(
        put(
            a,
            &folder,
            &key,
            "T-KQ1 New.md",
            Some(&first.version),
            b"two"
        ),
        Ok(second.clone())
    );
    assert_eq!(b.list(&folder).unwrap(), std::slice::from_ref(&second));
    assert_eq!(get(b, &folder, &key, &second.version), b"two");
}

fn a_missing_file_is_reported_not_recreated(a: &dyn RemoteStorage) {
    let folder = new_folder(a, "Missing");
    let key = ticket();
    assert_eq!(
        put(a, &folder, &key, "T-KQ1.md", Some("never-stored"), b"x"),
        Err(RemoteError::PreconditionFailed { current: None })
    );
    assert_eq!(
        a.download(&folder, &key, "never-stored", &mut Vec::new()),
        Err(RemoteError::NotFound)
    );
    assert_eq!(a.revisions(&folder, &key), Err(RemoteError::NotFound));
    assert_eq!(a.list(&folder), Ok(vec![]));
}

fn past_versions_stay_listed_and_downloadable(a: &dyn RemoteStorage, b: &dyn RemoteStorage) {
    let folder = new_folder(a, "Revisions");
    let key = RemoteKey::new(RemoteKind::Document, uuid::Uuid::new_v4().to_string());
    let first = put(a, &folder, &key, "Runbook.md", None, b"draft").unwrap();
    let second = put(
        a,
        &folder,
        &key,
        "Runbook.md",
        Some(&first.version),
        b"final text",
    )
    .unwrap();
    let revisions = b.revisions(&folder, &key).unwrap();
    assert_eq!(
        revisions
            .iter()
            .map(|r| (r.version.as_str(), r.size))
            .collect::<Vec<_>>(),
        [(first.version.as_str(), 5), (second.version.as_str(), 10)]
    );
    assert!(revisions.iter().all(|r| !r.modified.is_empty()));
    assert_eq!(get(b, &folder, &key, &first.version), b"draft");
    assert_eq!(
        b.download(&folder, &key, "no-such-version", &mut Vec::new()),
        Err(RemoteError::NotFound)
    );
}

fn kinds_separate_files_and_attachment_bytes_survive(a: &dyn RemoteStorage, b: &dyn RemoteStorage) {
    let folder = new_folder(a, "Kinds");
    let id = uuid::Uuid::new_v4().to_string();
    // Larger than two transfer chunks, and not valid UTF-8.
    let blob: Vec<u8> = (0..600_001u32).map(|n| (n % 251) as u8).collect();
    let mut expected = Vec::new();
    for kind in RemoteKind::ALL {
        let key = RemoteKey::new(kind, id.clone());
        let bytes = if kind == RemoteKind::Attachment {
            blob.clone()
        } else {
            kind.as_str().as_bytes().to_vec()
        };
        let file = put(a, &folder, &key, "same name", None, &bytes).unwrap();
        expected.push((file, bytes));
    }
    let empty = RemoteKey::new(RemoteKind::Attachment, uuid::Uuid::new_v4().to_string());
    expected.push((
        put(a, &folder, &empty, "empty.bin", None, b"").unwrap(),
        vec![],
    ));

    let mut listed = b.list(&folder).unwrap();
    listed.sort_by(|x, y| x.key.cmp(&y.key));
    let mut files: Vec<RemoteFile> = expected.iter().map(|(file, _)| file.clone()).collect();
    files.sort_by(|x, y| x.key.cmp(&y.key));
    assert_eq!(listed, files);
    for (file, bytes) in &expected {
        assert_eq!(file.size, bytes.len() as u64);
        assert!(get(b, &folder, &file.key, &file.version) == *bytes);
    }

    // A run's listing may leave out raw bytes, and nothing else.
    let mut records = b.list_records(&folder).unwrap();
    records.retain(|file| file.key.kind != RemoteKind::Attachment);
    records.sort_by(|x, y| x.key.cmp(&y.key));
    files.retain(|file| file.key.kind != RemoteKind::Attachment);
    assert_eq!(records, files);
}

fn unsafe_identifiers_are_refused(a: &dyn RemoteStorage) {
    let folder = new_folder(a, "Identifiers");
    let key = RemoteKey::new(RemoteKind::Ticket, "x' or name contains '");
    assert!(matches!(
        put(a, &folder, &key, "T.md", None, b"x"),
        Err(RemoteError::Other(_))
    ));
    assert!(matches!(a.list("../other"), Err(RemoteError::Other(_))));
}

/// `a` and `b` are two devices' handles on the same storage account.
fn contract(
    a: &dyn RemoteStorage,
    b: &dyn RemoteStorage,
    capabilities: RemoteCapabilities,
    named: Naming,
) {
    assert_eq!(a.capabilities(), capabilities);
    assert_eq!(b.capabilities(), capabilities);
    folders_are_found_created_once_and_required(a, b);
    a_created_file_is_listed_and_downloaded_by_another_device(a, b, named);
    a_repeated_create_never_duplicates(a, b);
    an_update_applies_only_to_the_version_last_synced(a, b, named);
    a_missing_file_is_reported_not_recreated(a);
    past_versions_stay_listed_and_downloadable(a, b);
    kinds_separate_files_and_attachment_bytes_survive(a, b);
    unsafe_identifiers_are_refused(a);
}

#[test]
fn the_fake_remote_meets_the_contract() {
    let a = FakeRemote::new();
    let b = a.clone();
    // The default fake behaves like Drive; tests switch it to conditional writes.
    contract(&a, &b, drive_capabilities(), readable);
    a.set_capabilities(RemoteCapabilities {
        conditional_writes: true,
        keeps_revisions: true,
    });
    assert!(b.capabilities().conditional_writes);
}

fn drive_capabilities() -> RemoteCapabilities {
    RemoteCapabilities {
        conditional_writes: false,
        keeps_revisions: true,
    }
}

#[test]
fn the_drive_adapter_meets_the_contract() {
    let sim = DriveSim::default();
    let connection = uuid::Uuid::new_v4().to_string();
    let a = DriveRemote::new(&connection, &Vault, &sim);
    let b = DriveRemote::new(&connection, &Vault, &sim);
    contract(&a, &b, drive_capabilities(), readable);
}

#[test]
fn the_s3_adapter_meets_the_contract() {
    let sim = S3Sim::default();
    let credentials = FakeCredentials::default();
    let a = S3Remote::new(s3_sim::target(), "ticketd/", &credentials, &sim).unwrap();
    let b = S3Remote::new(s3_sim::target(), "ticketd/", &credentials, &sim).unwrap();
    let conditional = RemoteCapabilities {
        conditional_writes: true,
        keeps_revisions: true,
    };
    contract(&a, &b, conditional, from_key);
}

/// The same contract on a real S3-compatible server, when one is configured (opt-in; see
/// `support/s3_live.rs`). What the simulator assumes about S3 is tested here against S3.
#[test]
fn live_the_s3_adapter_meets_the_contract() {
    let _exclusive = LIVE_S3
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(live) = s3_live::live() else { return };
    let (a, b) = (live.remote(), live.remote());
    let conditional = RemoteCapabilities {
        conditional_writes: true,
        keeps_revisions: true,
    };
    contract(&a, &b, conditional, from_key);
}

fn recorded_work_reaches_an_independent_workspace(
    origin_remote: &dyn RemoteStorage,
    reader_remote: &dyn RemoteStorage,
    connect: impl Fn(&mut Workspace),
) {
    let directory = tempfile::tempdir().unwrap();
    let desk = |name: &str| {
        let mut workspace = Workspace::open(directory.path().join(name)).unwrap();
        workspace
            .set_sync_settings(name, 60, AttachmentDownload::Automatic)
            .unwrap();
        connect(&mut workspace);
        workspace
    };
    let sync = |workspace: &mut Workspace, remote: &dyn RemoteStorage| {
        let status = workspace.sync_now(remote).unwrap();
        assert_eq!(status.recovery, None, "{:?}", status.recovery_message);
    };
    let mut origin = desk("Studio desktop");
    let ticket = origin.create_ticket("Fix sign-in").unwrap();
    let reference = &ticket.reference;
    origin
        .sync_upload_workspace(origin_remote, "Work review")
        .unwrap();
    sync(&mut origin, origin_remote);
    let folder = reader_remote.folders().unwrap().remove(0).id;
    let (mut reader, _) = desk("Reader desktop")
        .sync_download_workspace(reader_remote, &folder)
        .unwrap();
    sync(&mut reader, reader_remote);

    let independent = reader
        .add_activity_with_details(
            reference,
            "Reviewed the previous sign-in behavior",
            None,
            None,
            None,
        )
        .unwrap();
    let checkout = directory.path().join("sign-in-fix");
    let checkout = checkout.to_str().unwrap();
    let chat = origin
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: checkout.into(),
                folder_managed: false,
                links: vec![],
            },
        )
        .unwrap();
    let input = origin
        .save_chat_input(None, &chat.id, "private Chat input")
        .unwrap();
    origin
        .record_chat_submission(&chat.id, &input.id, "seed", ChatSubmissionIntent::NewTurn)
        .unwrap();
    origin
        .record_chat_observations(
            &chat.id,
            vec![
                ChatObservation::SubmissionAcknowledged {
                    attempt_id: "seed".into(),
                },
                ChatObservation::TurnStarted {
                    turn_id: "turn".into(),
                    native_turn_id: None,
                    origin: None,
                    harness: None,
                    native_session_id: None,
                },
                ChatObservation::SubmissionProcessing {
                    attempt_id: "seed".into(),
                    turn_id: "turn".into(),
                },
                ChatObservation::Tool {
                    tool_id: "private-tool".into(),
                    turn_id: Some("turn".into()),
                    owner: ChatOwner::Main,
                    name: "Shell".into(),
                    input: checkout.into(),
                    state: ChatToolState::Completed,
                    output: Some("private tool output".into()),
                },
                ChatObservation::InteractionRequested {
                    interaction_id: "approval".into(),
                    turn_id: Some("turn".into()),
                    owner: ChatOwner::Main,
                    kind: ChatInteractionKind::Approval,
                    native_request_id: Some("private approval ID".into()),
                    prompt: "private tool approval".into(),
                    reason: None,
                    tool_id: Some("private-tool".into()),
                },
            ],
        )
        .unwrap();
    origin.act_for_chat(&chat.id).unwrap();
    let started = origin
        .record_ticket_work(
            reference,
            TicketWorkAction::Start,
            "Reproduce sign-in",
            Some("start"),
        )
        .unwrap();
    let finished = origin
        .record_ticket_work(
            reference,
            TicketWorkAction::Finish,
            "Fixed sign-in and ran the checks",
            Some("finish"),
        )
        .unwrap();
    let later_start = origin
        .record_ticket_work(
            reference,
            TicketWorkAction::Start,
            "Compare the next candidate",
            Some("next-start"),
        )
        .unwrap();
    let later_progress = origin
        .record_ticket_work(
            reference,
            TicketWorkAction::Progress,
            "Comparing another candidate",
            Some("next-progress"),
        )
        .unwrap();
    origin
        .change_ticket(
            reference,
            TicketPatch {
                status: Some(Status::InReview),
                editing_agent: Some("codex".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let status = origin
        .ticket_history(reference)
        .unwrap()
        .into_iter()
        .find(|entry| entry.kind == "status")
        .unwrap();
    let evidence = origin
        .add_evidence(
            reference,
            EvidenceInput {
                kind: EvidenceKind::Worktree,
                name: "Sign-in worktree".into(),
                value: checkout.into(),
                editing_agent: None,
            },
        )
        .unwrap();
    let document = origin
        .create_document(Some("Test results"), "Three checks passed")
        .unwrap();
    origin
        .set_ticket_document(reference, &document.id, true)
        .unwrap();
    let attachment = origin
        .import_attachment_bytes("proof", "test-result.txt", b"test passed", |_, _| true)
        .unwrap();
    origin
        .set_ticket_attachment(reference, &attachment.id, true)
        .unwrap();
    let original_file = origin.ticket_files(reference).unwrap().remove(0);
    let original_doc = origin.context_links(reference, 10, 0).unwrap().remove(0);
    origin
        .set_sync_settings("Renamed desktop", 60, AttachmentDownload::Automatic)
        .unwrap();

    sync(&mut origin, origin_remote);
    sync(&mut reader, reader_remote);
    sync(&mut origin, origin_remote);
    sync(&mut reader, reader_remote);

    for workspace in [&origin, &reader] {
        let feed = workspace.activity_feed(reference, 20, 0).unwrap();
        let activities: Vec<_> = feed
            .iter()
            .filter_map(|entry| match entry {
                ActivityFeedEntry::Authored { activity } => Some(activity.clone()),
                ActivityFeedEntry::Automatic { .. } => None,
            })
            .collect();
        assert_eq!(activities.len(), 5);
        assert_eq!(
            workspace
                .latest_review_report(reference)
                .unwrap()
                .unwrap()
                .activity_id,
            finished.activity.id,
            "later progress stays out of review on each desktop"
        );
        for activity in [
            &started.activity,
            &finished.activity,
            &later_start.activity,
            &later_progress.activity,
            &independent,
        ] {
            assert!(
                activities.contains(activity),
                "missing Activity {}",
                activity.brief
            );
        }
        let recorded: Vec<_> = feed
            .into_iter()
            .filter_map(|entry| match entry {
                ActivityFeedEntry::Automatic { event, .. } if event.kind == "status" => Some(event),
                _ => None,
            })
            .collect();
        let [recorded] = recorded.as_slice() else {
            panic!("expected one recorded status change, got {recorded:?}");
        };
        assert_eq!(recorded.origin, status.origin);
        assert_eq!(recorded.timestamp, status.timestamp);
        assert_eq!(recorded.from_value, status.from_value);
        assert_eq!(recorded.to_value, status.to_value);
    }
    assert_eq!(
        origin.evidence(reference, 10, 0).unwrap()[0].value,
        checkout
    );
    let received_evidence = reader.evidence(reference, 10, 0).unwrap().remove(0);
    assert_eq!(received_evidence.id, evidence.id);
    assert_eq!(received_evidence.value, "sign-in-fix");
    assert!(evidence.origin.is_some());
    assert_eq!(received_evidence.origin, evidence.origin);
    let received_file = reader.ticket_files(reference).unwrap().remove(0);
    assert!(original_file.origin.is_some());
    assert!(original_file.link_origin.is_some());
    assert_eq!(received_file.origin, original_file.origin);
    assert_eq!(received_file.link_origin, original_file.link_origin);
    let received_doc = reader.context_links(reference, 10, 0).unwrap().remove(0);
    assert!(original_doc.origin.is_some());
    assert!(original_doc.link_origin.is_some());
    assert_eq!(received_doc.origin, original_doc.origin);
    assert_eq!(received_doc.link_origin, original_doc.link_origin);
    assert_eq!(
        std::fs::read(reader.attachment_open_path(&attachment.id).unwrap()).unwrap(),
        b"test passed"
    );
    assert_eq!(
        reader.show_document(&document.id).unwrap().body,
        "Three checks passed"
    );
    assert_eq!(origin.chat_pending_interactions(&chat.id).unwrap().len(), 1);
    assert!(reader.chat(&chat.id).is_err());
    assert!(reader.ticket_work_attempts(reference).unwrap().is_empty());

    let escaped_checkout = checkout.replace('\\', "\\\\");
    for file in reader_remote.list(&folder).unwrap() {
        if file.key.kind == RemoteKind::Attachment {
            continue;
        }
        let file =
            String::from_utf8(get(reader_remote, &folder, &file.key, &file.version)).unwrap();
        for local in [
            checkout,
            escaped_checkout.as_str(),
            &chat.id,
            "private Chat input",
            "private tool output",
            "private tool approval",
            "private approval ID",
        ] {
            assert!(
                !file.contains(local),
                "a sync file contains private host data"
            );
        }
    }
}

#[test]
fn project_instructions_sync_through_google_drive() {
    let sim = DriveSim::default();
    let connection = uuid::Uuid::new_v4().to_string();
    let a = DriveRemote::new(&connection, &Vault, &sim);
    let b = DriveRemote::new(&connection, &Vault, &sim);
    project_instructions_round_trip(&a, &b, |workspace| {
        workspace
            .sync_connect(&connection, "test@example.com")
            .unwrap();
    });
}

#[test]
fn project_instructions_sync_through_s3() {
    let sim = S3Sim::default();
    let credentials = FakeCredentials::default();
    let a = S3Remote::new(s3_sim::target(), "ticketd/", &credentials, &sim).unwrap();
    let b = S3Remote::new(s3_sim::target(), "ticketd/", &credentials, &sim).unwrap();
    project_instructions_round_trip(&a, &b, s3_connection(s3_sim::target(), "ticketd/"));
}

#[test]
fn live_project_instructions_sync_through_s3() {
    let _exclusive = LIVE_S3
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(live) = s3_live::live() else { return };
    let (a, b) = (live.remote(), live.remote());
    project_instructions_round_trip(&a, &b, s3_connection(live.target(), &live.prefix));
}

fn project_instructions_round_trip(
    a: &dyn RemoteStorage,
    b: &dyn RemoteStorage,
    connect: impl Fn(&mut Workspace),
) {
    use ticketd_core::{
        InstructionMode, InstructionTopic, ProjectWorkflowGuideChoice, ProjectWorkflowGuideMode,
        WriteRequest, WriteResult,
    };

    let directory = tempfile::tempdir().unwrap();
    let desk = |name: &str| {
        let mut workspace = Workspace::open(directory.path().join(name)).unwrap();
        workspace
            .set_sync_settings(name, 60, AttachmentDownload::Automatic)
            .unwrap();
        connect(&mut workspace);
        workspace
    };
    let sync = |workspace: &mut Workspace, remote: &dyn RemoteStorage| {
        let status = workspace.sync_now(remote).unwrap();
        assert_eq!(status.recovery, None, "{:?}", status.recovery_message);
    };
    let mut source = desk("First desktop");
    let project = source
        .create_project("Website", directory.path().to_str().unwrap())
        .unwrap();
    let WriteResult::Document(guide) = source
        .write(None, WriteRequest::CreateWorkflowGuide)
        .unwrap()
    else {
        unreachable!("creating a guide returns a Document")
    };
    source
        .choose_project_workflow_guide(
            &project.id,
            &ProjectWorkflowGuideChoice::Guide(guide.id.clone()),
        )
        .unwrap();
    let topic = InstructionTopic::Files;
    let document = source
        .create_project_topic_instructions(
            &project.id,
            topic,
            "Save screenshots.",
            InstructionMode::Replace,
        )
        .unwrap();
    source
        .sync_upload_workspace(a, "Shared instructions")
        .unwrap();
    sync(&mut source, a);
    let folder = b.folders().unwrap().remove(0).id;
    let (mut peer, _) = desk("Second desktop")
        .sync_download_workspace(b, &folder)
        .unwrap();
    sync(&mut peer, b);

    let choice = peer.project_instructions(&project.id).unwrap();
    assert_eq!(choice.guide_mode, ProjectWorkflowGuideMode::Guide);
    assert_eq!(choice.guide_id, Some(guide.id));
    let received = peer
        .project_topic_instructions(&project.id, topic)
        .unwrap()
        .unwrap();
    assert_eq!(received.id, document.id);
    assert_eq!(received.body, "Save screenshots.");
    assert_eq!(received.instruction_mode, Some(InstructionMode::Replace));
    assert!(peer.topic_instructions(topic).unwrap().is_none());

    peer.choose_project_workflow_guide(&project.id, &ProjectWorkflowGuideChoice::None)
        .unwrap();
    peer.set_project_topic_mode(&project.id, topic, InstructionMode::Append)
        .unwrap();
    sync(&mut peer, b);
    sync(&mut source, a);
    let choice = source.project_instructions(&project.id).unwrap();
    assert_eq!(choice.guide_mode, ProjectWorkflowGuideMode::None);
    assert!(choice.effective_guide.is_none());
    let received = source
        .project_topic_instructions(&project.id, topic)
        .unwrap()
        .unwrap();
    assert_eq!(received.id, document.id);
    assert_eq!(received.instruction_mode, Some(InstructionMode::Append));
    assert!(source.sync_conflicts().unwrap().is_empty());
}

#[test]
fn recorded_work_syncs_between_two_workspaces_through_drive() {
    let sim = DriveSim::default();
    let connection = uuid::Uuid::new_v4().to_string();
    let a = DriveRemote::new(&connection, &Vault, &sim);
    let b = DriveRemote::new(&connection, &Vault, &sim);
    recorded_work_reaches_an_independent_workspace(&a, &b, |workspace| {
        workspace
            .sync_connect(&connection, "test@example.com")
            .unwrap();
    });
}

fn s3_connection(target: S3Target, prefix: &str) -> impl Fn(&mut Workspace) {
    let binding = S3Binding {
        bucket: target.bucket().into(),
        prefix: prefix.into(),
        profile: "test".into(),
        aws_cli_path: None,
        endpoint: Some(target.endpoint().unwrap_or_default().to_owned()),
    };
    move |workspace| {
        workspace
            .sync_connect_s3(&binding, "arn:aws:iam::123456789012:user/ticketd")
            .unwrap();
    }
}

#[test]
fn recorded_work_syncs_between_two_workspaces_through_s3() {
    let sim = S3Sim::default();
    let credentials = FakeCredentials::default();
    let a = S3Remote::new(s3_sim::target(), "ticketd/", &credentials, &sim).unwrap();
    let b = S3Remote::new(s3_sim::target(), "ticketd/", &credentials, &sim).unwrap();
    recorded_work_reaches_an_independent_workspace(
        &a,
        &b,
        s3_connection(s3_sim::target(), "ticketd/"),
    );
}

#[test]
fn live_recorded_work_syncs_between_two_workspaces_through_s3() {
    let _exclusive = LIVE_S3
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(live) = s3_live::live() else { return };
    let (a, b) = (live.remote(), live.remote());
    recorded_work_reaches_an_independent_workspace(
        &a,
        &b,
        s3_connection(live.target(), &live.prefix),
    );
}

#[test]
fn the_fake_fails_the_chosen_call_and_can_lose_a_write_response() {
    let remote = FakeRemote::new();
    let folder = new_folder(&remote, "Faults");
    let key = ticket();
    remote.fail(RemoteOp::List, 2, RemoteError::Offline);
    assert_eq!(remote.list(&folder), Ok(vec![]));
    assert_eq!(remote.list(&folder), Err(RemoteError::Offline));
    assert_eq!(remote.list(&folder), Ok(vec![]));

    remote.fail(RemoteOp::Write, 1, RemoteError::StorageFull);
    assert_eq!(
        put(&remote, &folder, &key, "T.md", None, b"x"),
        Err(RemoteError::StorageFull)
    );
    assert_eq!(remote.list(&folder), Ok(vec![]));

    remote.drop_write(1, RemoteError::Offline);
    assert_eq!(
        put(&remote, &folder, &key, "T.md", None, b"x"),
        Err(RemoteError::Offline)
    );
    let stored = remote.list(&folder).unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(
        put(&remote, &folder, &key, "T.md", None, b"x"),
        Ok(stored[0].clone())
    );
    assert_eq!(remote.revisions(&folder, &key).unwrap().len(), 1);
    assert_eq!(remote.calls().last(), Some(&RemoteOp::Revisions));
}

#[test]
fn the_fake_reorders_and_thins_listings_and_loses_files_and_folders() {
    let remote = FakeRemote::new();
    let folder = new_folder(&remote, "Listings");
    let (first, second) = (ticket(), ticket());
    put(&remote, &folder, &first, "1.md", None, b"1").unwrap();
    put(&remote, &folder, &second, "2.md", None, b"2").unwrap();
    let ordered = remote.list(&folder).unwrap();
    remote.reverse_listings(true);
    let mut reversed = remote.list(&folder).unwrap();
    reversed.reverse();
    assert_eq!(reversed, ordered);

    remote.omit_from_next_listing(std::slice::from_ref(&first));
    let thinned = remote.list(&folder).unwrap();
    assert_eq!(thinned.len(), 1);
    assert_eq!(thinned[0].key, second);
    assert_eq!(remote.list(&folder).unwrap().len(), 2);

    remote.set_now("2026-11-11T08:00:00Z");
    let updated = put(
        &remote,
        &folder,
        &first,
        "1.md",
        Some(&ordered.iter().find(|f| f.key == first).unwrap().version),
        b"1b",
    )
    .unwrap();
    let revisions = remote.revisions(&folder, &first).unwrap();
    assert_eq!(revisions[1].modified, "2026-11-11T08:00:00Z");
    assert_eq!(revisions[1].version, updated.version);

    assert!(remote.remove_file(&folder, &first));
    assert_eq!(remote.list(&folder).unwrap().len(), 1);
    remote.remove_folder(&folder);
    assert_eq!(remote.list(&folder), Err(RemoteError::FolderMissing));
}
