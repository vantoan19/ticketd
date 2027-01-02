//! What a Chat knows about the Artifacts saved from it, and the one way a private Chat
//! file enters the Workspace.

#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.

use std::fs;

use ticketd_core::{
    Artifact, ArtifactRevision, ArtifactSource, ArtifactType, Chat, ChatArtifactFile,
    ChatAttachmentContent, ChatFilePreviewReceipt, ChatFileRefreshError, ChatObservation,
    ChatSubmissionIntent, NewArtifact, NewArtifactMember, NewChat, Workspace,
};

struct Setup {
    dir: tempfile::TempDir,
    host: Workspace,
    chat: Chat,
}

fn setup() -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("work");
    fs::create_dir(&folder).unwrap();
    let mut host = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let chat = host
        .create_chat(
            None,
            NewChat {
                title: Some("Checkout review".into()),
                harness: "claude-code".into(),
                execution_folder: folder.to_str().unwrap().into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    Setup { dir, host, chat }
}

impl Setup {
    /// A `ticketd` command the Chat's harness runs: its own connection, acting for the Chat.
    fn cli(&self) -> Workspace {
        let mut cli = Workspace::open(self.dir.path().join("workspace.sqlite3")).unwrap();
        cli.act_for_chat(&self.chat.id).unwrap();
        cli
    }

    fn start_turn(&mut self, turn: &str) {
        let input = self
            .host
            .save_chat_input(None, &self.chat.id, "Design a checkout")
            .unwrap();
        let attempt = format!("attempt-{turn}");
        self.host
            .record_chat_submission(
                &self.chat.id,
                &input.id,
                &attempt,
                ChatSubmissionIntent::NewTurn,
            )
            .unwrap();
        self.host
            .record_chat_observations(
                &self.chat.id,
                vec![
                    ChatObservation::SubmissionAcknowledged {
                        attempt_id: attempt.clone(),
                    },
                    ChatObservation::TurnStarted {
                        turn_id: turn.into(),
                        native_turn_id: None,
                        origin: None,
                        harness: None,
                        native_session_id: None,
                    },
                    ChatObservation::SubmissionProcessing {
                        attempt_id: attempt,
                        turn_id: turn.into(),
                    },
                ],
            )
            .unwrap();
    }

    fn source(&self, contents: &str) -> NewArtifactMember {
        let path = self.dir.path().join(format!("{contents}.html"));
        fs::write(&path, contents).unwrap();
        member(ArtifactSource::Path(path))
    }
}

fn member(source: ArtifactSource) -> NewArtifactMember {
    NewArtifactMember {
        name: Some("index.html".into()),
        role: "primary".into(),
        source,
    }
}

fn new_artifact(member: NewArtifactMember) -> NewArtifact {
    NewArtifact {
        title: "Checkout flow".into(),
        summary: None,
        artifact_type: ArtifactType::Design,
        members: vec![member],
        primary: None,
        agent: Some("designer".into()),
        alternative_of: None,
        note: None,
    }
}

fn revise(cli: &mut Workspace, saved: &Artifact, member: NewArtifactMember) -> Artifact {
    cli.revise_artifact(
        "revise",
        &saved.id,
        ArtifactRevision {
            expected_version_id: saved.current_version_id.clone(),
            members: vec![member],
            primary: None,
            agent: Some("designer".into()),
            note: None,
        },
    )
    .unwrap()
    .artifact
}

#[test]
fn a_chat_keeps_the_exact_version_each_turn_saved() {
    let mut setup = setup();
    setup.start_turn("first");
    let first = setup.source("v1");
    let saved = setup
        .cli()
        .save_artifact("save", new_artifact(first))
        .unwrap();
    // A retry is the same save, not a second credit.
    let again = setup.source("v1");
    setup
        .cli()
        .save_artifact("save", new_artifact(again))
        .unwrap();
    let second = setup.source("v2");
    let revised = revise(&mut setup.cli(), &saved, second);

    let versions = setup.host.chat_artifacts(&setup.chat.id).unwrap();
    assert_eq!(
        versions
            .iter()
            .map(|each| (
                each.turn_id.as_deref(),
                each.card.number,
                each.card.version_id.as_str()
            ))
            .collect::<Vec<_>>(),
        [
            (Some("first"), 1, saved.version.id.as_str()),
            (Some("first"), 2, revised.version.id.as_str()),
        ]
    );
    let pinned = &versions[0].card;
    assert_eq!(pinned.title, "Checkout flow");
    assert_eq!(pinned.current_version_id, revised.version.id);
    assert!(!pinned.incomplete && !pinned.released);
}

#[test]
fn a_save_outside_any_chat_credits_none() {
    let mut setup = setup();
    let source = setup.source("v1");
    let saved = setup
        .host
        .save_artifact("save", new_artifact(source))
        .unwrap();

    assert!(
        setup
            .host
            .chat_artifacts(&setup.chat.id)
            .unwrap()
            .is_empty()
    );
    assert!(
        setup
            .host
            .artifact_origin_chat(&saved.version.id)
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_trashed_chat_is_no_longer_named_and_the_artifact_stays() {
    let mut setup = setup();
    let source = setup.source("v1");
    let saved = setup
        .cli()
        .save_artifact("save", new_artifact(source))
        .unwrap();
    let origin = setup.host.artifact_origin_chat(&saved.version.id).unwrap();
    assert_eq!(
        origin.and_then(|chat| chat.title).as_deref(),
        Some("Checkout review")
    );

    setup.host.set_chat_trashed(&setup.chat.id, true).unwrap();

    assert!(
        setup
            .host
            .artifact_origin_chat(&saved.version.id)
            .unwrap()
            .is_none()
    );
    let card = setup
        .host
        .artifact_card(&saved.id, &saved.version.id)
        .unwrap();
    assert_eq!(card.map(|card| card.number), Some(1));
}

#[test]
fn a_private_chat_file_enters_the_workspace_only_when_it_is_saved() {
    let mut setup = setup();
    let sent =
        ChatAttachmentContent::from_data_url("sketch.txt", "data:text/plain;base64,c2tldGNo", 100)
            .unwrap();
    let input = setup
        .host
        .save_chat_input_with_attachments(None, &setup.chat.id, "Look", &[sent])
        .unwrap();
    assert!(setup.host.attachments(50, 0).unwrap().is_empty());

    let copy = setup
        .host
        .chat_file_copy(
            &setup.chat.id,
            &ChatArtifactFile::Sent {
                id: input.attachments[0].id.clone(),
            },
        )
        .unwrap();
    let saved = setup
        .host
        .save_artifact(
            "save",
            NewArtifact {
                members: vec![NewArtifactMember {
                    name: None,
                    role: "primary".into(),
                    source: copy.source.clone(),
                }],
                ..new_artifact(member(copy.source.clone()))
            },
        )
        .unwrap();

    assert_eq!(saved.version.primary, "sketch.txt");
    assert_eq!(saved.version.members[0].size_bytes, 6);
    let listed = setup.host.chat_artifacts(&setup.chat.id).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].turn_id, None);
}

#[test]
fn a_chat_can_continue_the_artifact_it_saved() {
    let mut setup = setup();
    setup.start_turn("first");
    let first = setup.source("v1");
    let saved = setup
        .cli()
        .save_artifact("save", new_artifact(first))
        .unwrap();
    let sent =
        ChatAttachmentContent::from_data_url("index.html", "data:text/plain;base64,djI=", 100)
            .unwrap();
    let input = setup
        .host
        .save_chat_input_with_attachments(None, &setup.chat.id, "Look", &[sent])
        .unwrap();

    let options = setup
        .host
        .chat_artifact_save_options(
            &setup.chat.id,
            &ChatArtifactFile::Sent {
                id: input.attachments[0].id.clone(),
            },
        )
        .unwrap();

    assert_eq!(options.owner, None);
    let offered: Vec<_> = options
        .continuations
        .iter()
        .map(|each| each.artifact_id.as_str())
        .collect();
    assert_eq!(offered, [saved.id.as_str()]);
}

#[test]
fn only_a_file_inside_the_chats_folder_can_be_copied() {
    let setup = setup();
    let outside = setup.dir.path().join("secret.txt");
    fs::write(&outside, "secret").unwrap();
    for path in ["../secret.txt", outside.to_str().unwrap()] {
        assert!(
            setup
                .host
                .chat_file_copy(
                    &setup.chat.id,
                    &ChatArtifactFile::Path { path: path.into() }
                )
                .is_err()
        );
    }
}

#[test]
fn explicitly_saved_picture_copies_outlive_the_working_file_and_portable_restore() {
    let mut setup = setup();
    let scratch = setup.dir.path().join("work/scratch");
    fs::create_dir(&scratch).unwrap();
    let original = scratch.join("working.png");
    let image = ChatAttachmentContent::from_image_data_url(
        "working.png",
        "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+ip1sAAAAASUVORK5CYII=",
    )
    .unwrap();
    fs::write(&original, image.bytes()).unwrap();
    let receipt = ChatFilePreviewReceipt::capture_matching(&scratch, &original, image.bytes())
        .expect("a verified working image");
    let copied_bytes = receipt.read_unchanged_checked().unwrap();
    assert!(setup.host.attachments(50, 0).unwrap().is_empty());

    let copy = setup
        .host
        .chat_step_picture_copy(&setup.chat.id, "picture-id", &copied_bytes)
        .unwrap();
    let artifact = setup
        .host
        .save_artifact(
            "save-picture",
            NewArtifact {
                title: "Approved screenshot".into(),
                artifact_type: ArtifactType::Image,
                agent: None,
                ..new_artifact(NewArtifactMember {
                    name: None,
                    role: "primary".into(),
                    source: copy.source.clone(),
                })
            },
        )
        .unwrap();
    drop(copy);

    let ticket = setup.host.create_ticket("Check the screenshot").unwrap();
    let support = setup
        .host
        .import_attachment_bytes("upload-picture", "support.png", &copied_bytes, |_, _| true)
        .unwrap();
    setup
        .host
        .set_ticket_attachment(&ticket.reference, &support.id, true)
        .unwrap();

    let sent = setup
        .host
        .save_chat_input_with_attachments(None, &setup.chat.id, "Here is the screenshot", &[image])
        .unwrap();
    let attempt_id = "send-picture";
    setup
        .host
        .record_chat_submission(
            &setup.chat.id,
            &sent.id,
            attempt_id,
            ChatSubmissionIntent::NewTurn,
        )
        .unwrap();
    setup
        .host
        .record_chat_observations(
            &setup.chat.id,
            vec![ChatObservation::SubmissionAcknowledged {
                attempt_id: attempt_id.into(),
            }],
        )
        .unwrap();
    let sent_id = &sent.attachments[0].id;

    setup.host.set_chat_trashed(&setup.chat.id, true).unwrap();
    assert_eq!(fs::read(&original).unwrap(), copied_bytes);
    setup.host.set_chat_trashed(&setup.chat.id, false).unwrap();
    fs::remove_file(&original).unwrap();
    assert!(matches!(
        receipt.read_unchanged_checked(),
        Err(ChatFileRefreshError::Gone)
    ));

    let backup = setup.dir.path().join("saved.ticketd-backup");
    setup.host.backup(&backup).unwrap();
    let restored_dir = tempfile::tempdir().unwrap();
    let restored_path = restored_dir.path().join("workspace.sqlite3");
    Workspace::restore(&restored_path, &backup).unwrap();
    let restored = Workspace::open(&restored_path).unwrap();
    for workspace in [&setup.host, &restored] {
        let export = tempfile::tempdir().unwrap();
        let files = export.path().join("artifact");
        workspace
            .export_artifact(&artifact.id, Some(&artifact.version.id), &files)
            .unwrap();
        assert_eq!(
            fs::read(files.join("screenshot.png")).unwrap(),
            copied_bytes
        );
        assert_eq!(
            workspace.ticket_attachments(&ticket.reference).unwrap()[0].id,
            support.id
        );
        workspace
            .export_attachment(&support.id, export.path().join("support.png"))
            .unwrap();
        assert_eq!(
            fs::read(export.path().join("support.png")).unwrap(),
            copied_bytes
        );
        assert_eq!(
            workspace
                .chat_attachment_content(&setup.chat.id, sent_id)
                .unwrap()
                .bytes(),
            copied_bytes
        );
    }
}
