//! The record beside a Chat message that carries a Design: what stays through an edit of
//! a queued message and a restore.

#![allow(clippy::unwrap_used)] // Setup and assertions that fail fail the test.

use std::fs;

use ticketd_core::{
    AgentRequestState, Artifact, ArtifactPin, ArtifactSource, ArtifactType, DesignChanges,
    FileLocator, NewArtifact, NewArtifactMember, NewChat, Workspace,
};

struct Desk {
    dir: tempfile::TempDir,
    workspace: Workspace,
    chat: String,
}

fn desk() -> Desk {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: dir.path().to_str().unwrap().into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap()
        .id;
    Desk {
        dir,
        workspace,
        chat,
    }
}

impl Desk {
    fn artifact(&mut self, request_id: &str, artifact_type: ArtifactType) -> Artifact {
        let path = self.dir.path().join(format!("{request_id}.html"));
        fs::write(&path, "<p>one</p>").unwrap();
        self.workspace
            .save_artifact(
                request_id,
                NewArtifact {
                    title: "Checkout".into(),
                    summary: None,
                    artifact_type,
                    members: vec![NewArtifactMember {
                        name: Some("bag.html".into()),
                        role: "page".into(),
                        source: ArtifactSource::Path(path),
                    }],
                    primary: Some("bag.html".into()),
                    agent: None,
                    alternative_of: None,
                    note: None,
                },
            )
            .unwrap()
    }

    fn link(&self, artifact: &Artifact) -> String {
        self.workspace
            .artifact_uri(&artifact.id, &ArtifactPin::Current)
            .unwrap()
    }

    fn mentioned(&self, artifact: &Artifact) -> Vec<(String, String)> {
        self.workspace
            .design_mentions(&artifact.id)
            .unwrap()
            .into_iter()
            .map(|mention| (mention.message_id, mention.version_id))
            .collect()
    }
}

#[test]
fn a_message_records_each_design_it_links_to_with_the_version() {
    let mut desk = desk();
    let checkout = desk.artifact("checkout", ArtifactType::Design);
    let account = desk.artifact("account", ArtifactType::Design);
    let report = desk.artifact("report", ArtifactType::File);
    let text = format!(
        "Compare [this]({}) with {} and {}.",
        desk.link(&checkout),
        desk.link(&account),
        desk.link(&report)
    );

    let message = desk
        .workspace
        .save_chat_input(Some("first"), &desk.chat, &text)
        .unwrap();

    for design in [&checkout, &account] {
        assert_eq!(
            desk.mentioned(design),
            [(message.id.clone(), design.version.id.clone())]
        );
    }
    assert_eq!(desk.mentioned(&report), []);

    // Taken back, the message counts for nothing.
    desk.workspace
        .withdraw_chat_input(&desk.chat, &message.id)
        .unwrap();
    assert_eq!(desk.mentioned(&checkout), []);
}

#[test]
fn a_send_keeps_its_comments_through_an_edit_and_gives_no_right_after_a_restore() {
    let mut desk = desk();
    let design = desk.artifact("checkout", ArtifactType::Design);
    let comment = desk
        .workspace
        .start_artifact_discussion(
            &design.id,
            &design.version.id,
            "bag.html",
            &FileLocator::Whole,
            "Make the total bigger",
            None,
        )
        .unwrap()
        .id;
    let changes = DesignChanges {
        artifact_id: design.id.clone(),
        version_id: design.version.id.clone(),
        discussion_ids: vec![comment.clone()],
        agent_id: None,
    };
    desk.workspace
        .prepare_design_changes("send", &desk.chat, &changes)
        .unwrap();
    // A record without its message counts for nothing.
    assert_eq!(
        desk.workspace.design_requests(&design.id).unwrap().requests,
        []
    );
    let queued = desk
        .workspace
        .save_chat_input(Some("send"), &desk.chat, "Make this change")
        .unwrap();
    assert!(
        desk.workspace
            .prepare_design_changes("twice", &desk.chat, &changes)
            .is_err()
    );

    desk.workspace
        .confirm_chat_queue_edit(&desk.chat, &queued.id, "hold")
        .unwrap();
    let edited = desk
        .workspace
        .save_chat_input_replacing(
            Some("edited"),
            &desk.chat,
            "Make this change, please",
            &[],
            std::slice::from_ref(&queued.id),
        )
        .unwrap();

    let requests = desk.workspace.design_requests(&design.id).unwrap().requests;
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].message_id, edited.id);
    assert_eq!(requests[0].state, AgentRequestState::Waiting);
    assert_eq!(requests[0].comments[0].discussion_id, comment);
    assert!(
        desk.workspace
            .design_message_context(&desk.chat, &edited.id)
            .unwrap()
            .unwrap()
            .contains("Make the total bigger")
    );

    let backup = desk.dir.path().join("backup.sqlite3");
    let restored = desk.dir.path().join("restored.sqlite3");
    desk.workspace.backup(&backup).unwrap();
    Workspace::restore(&restored, &backup).unwrap();
    let restored = Workspace::open(&restored).unwrap();

    let requests = restored.design_requests(&design.id).unwrap().requests;
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].state, AgentRequestState::Unanswered);
    assert_eq!(requests[0].comments[0].discussion_id, comment);
}
