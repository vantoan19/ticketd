//! A revision a person asked for from an Artifact discussion: one request, one result,
//! delivered only by the addressed Agent's save during that request's turn.
#![allow(clippy::unwrap_used, clippy::panic)] // Setup and assertions that fail fail the test.

use std::{
    fs,
    path::{Path, PathBuf},
};

use ticketd_core::{
    Addressing, AgentChanges, AgentRequest, ArtifactRevision, ArtifactSave, ArtifactSaveStatus,
    ArtifactSource, ArtifactType, ChangeCheck, ChangeTarget, ChatObservation, ChatSubmissionIntent,
    DiscussionOutcomeKind, DiscussionSource, Error, FileLocator, NewAgentRequest, NewArtifact,
    NewArtifactMember, NewChat, Workspace,
};

use crate::support::sync_desks::Devices;

fn member(directory: &Path, contents: &str) -> NewArtifactMember {
    let folder = directory.join(contents);
    fs::create_dir_all(&folder).unwrap();
    let path: PathBuf = folder.join("pay.png");
    fs::write(&path, contents).unwrap();
    NewArtifactMember {
        name: Some("pay.png".into()),
        role: "screen".into(),
        source: ArtifactSource::Path(path),
    }
}

fn revision(directory: &Path, expected: &str, contents: &str) -> ArtifactRevision {
    ArtifactRevision {
        expected_version_id: expected.into(),
        members: vec![member(directory, contents)],
        primary: None,
        agent: Some("Designer".into()),
        note: None,
    }
}

/// An Artifact with one comment on v1 and a request to revise it, delivered to the
/// lead whose turn is running.
struct Fixture {
    dir: tempfile::TempDir,
    person: Workspace,
    artifact: String,
    v1: String,
    discussion: String,
    request: AgentRequest,
}

fn start(workspace: &mut Workspace, directory: &Path) -> (String, String, String) {
    let artifact = workspace
        .save_artifact(
            "save",
            NewArtifact {
                title: "Checkout".into(),
                summary: None,
                artifact_type: ArtifactType::Image,
                members: vec![member(directory, "first")],
                primary: None,
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap();
    let discussion = workspace
        .start_artifact_discussion(
            &artifact.id,
            &artifact.version.id,
            "pay.png",
            &FileLocator::Whole,
            "Is this safe?",
            None,
        )
        .unwrap();
    (artifact.id, artifact.version.id, discussion.id)
}

fn ask(workspace: &mut Workspace, artifact: &str, version: &str, discussion: &str) -> AgentRequest {
    let agent = workspace
        .create_agent(AgentChanges {
            name: Some("Designer".into()),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent
        .id;
    workspace
        .request_change(
            NewAgentRequest {
                request_id: "revise".into(),
                discussion_id: discussion.into(),
                agent_id: agent,
                question: "Update the pending screen".into(),
                excluded: Vec::new(),
                chat: NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: "/work/here".into(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            },
            &ChangeTarget::Artifact {
                id: artifact.into(),
                version_id: version.into(),
            },
        )
        .unwrap()
}

/// What the Chat Host does with the request, up to the running turn.
fn deliver(workspace: &mut Workspace, request: &AgentRequest) {
    let chat = request.chat_id.clone();
    let message = workspace
        .save_chat_input(Some(&request.id), &chat, "Update the pending screen")
        .unwrap();
    let Addressing::Addressed(input) = workspace.address_chat_input(&chat, &message.id).unwrap()
    else {
        panic!("the request should be addressed");
    };
    workspace
        .record_chat_submission(&chat, &message.id, "attempt", ChatSubmissionIntent::NewTurn)
        .unwrap();
    workspace
        .record_chat_context_receipt(&chat, "attempt", None, &input)
        .unwrap();
    workspace
        .record_chat_observations(
            &chat,
            vec![
                ChatObservation::TurnStarted {
                    turn_id: "turn-1".into(),
                    native_turn_id: None,
                    origin: None,
                    harness: None,
                    native_session_id: None,
                },
                ChatObservation::SubmissionProcessing {
                    attempt_id: "attempt".into(),
                    turn_id: "turn-1".into(),
                },
            ],
        )
        .unwrap();
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let mut person = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    person.act_as_local_person().unwrap();
    let (artifact, v1, discussion) = start(&mut person, dir.path());
    let request = ask(&mut person, &artifact, &v1, &discussion);
    deliver(&mut person, &request);
    Fixture {
        dir,
        person,
        artifact,
        v1,
        discussion,
        request,
    }
}

impl Fixture {
    /// The `ticketd` CLI as the Chat's harness runs it.
    fn command_line(&self, chat: &str) -> Workspace {
        let mut command = Workspace::open(self.dir.path().join("workspace.sqlite3")).unwrap();
        command.act_for_chat(chat).unwrap();
        command
    }

    fn save(&self, id: &str, expected: &str, contents: &str) -> Result<ArtifactSave, Error> {
        self.command_line(&self.request.chat_id).revise_artifact(
            id,
            &self.artifact,
            revision(self.dir.path(), expected, contents),
        )
    }

    fn check(&self) -> ChangeCheck {
        self.person.change_requests(&self.discussion).unwrap()[0]
            .check
            .clone()
    }

    fn versions(&self) -> usize {
        self.person.artifact_history(&self.artifact).unwrap().len()
    }

    fn outcomes(&self) -> Vec<(DiscussionOutcomeKind, Option<String>)> {
        self.person
            .discussion(&self.discussion, 50, 0)
            .unwrap()
            .discussion
            .outcomes
            .into_iter()
            .map(|outcome| (outcome.kind, outcome.revision))
            .collect()
    }
}

#[test]
fn one_request_gives_one_version_linked_to_its_discussion() {
    let f = fixture();

    let saved = f.save("a", &f.v1, "second").unwrap();
    let again = f.save("b", &f.v1, "second").unwrap();
    let another = f.save("c", &f.v1, "third");

    let v2 = saved.artifact.version.id;
    assert_eq!(saved.status, ArtifactSaveStatus::Saved);
    assert_eq!(again.artifact.version.id, v2);
    assert!(another.is_err());
    assert_eq!(f.versions(), 2);
    assert_eq!(
        f.outcomes(),
        [(DiscussionOutcomeKind::Artifact, Some(v2.clone()))]
    );
    assert_eq!(
        f.check(),
        ChangeCheck::ArtifactSaved {
            artifact_id: f.artifact.clone(),
            version_id: v2,
            number: 2,
        }
    );
    // The original pin stays on the reviewed version.
    let pinned = f.person.discussion(&f.discussion, 1, 0).unwrap().discussion;
    assert_eq!(pinned.file.unwrap().version_number, Some(1));
}

#[test]
fn saving_what_is_saved_already_ends_the_request_with_no_version() {
    let f = fixture();

    let first = f.save("a", &f.v1, "first").unwrap();
    let again = f.save("b", &f.v1, "first").unwrap();

    assert_eq!(first.status, ArtifactSaveStatus::Unchanged);
    assert_eq!(again.status, ArtifactSaveStatus::Unchanged);
    assert_eq!(f.versions(), 1);
    assert_eq!(f.outcomes(), [(DiscussionOutcomeKind::Artifact, None)]);
    assert_eq!(f.check(), ChangeCheck::ArtifactUnchanged);
}

#[test]
fn a_save_that_met_a_newer_version_waits_for_the_person() {
    let mut f = fixture();
    let current = f
        .person
        .revise_artifact("mine", &f.artifact, revision(f.dir.path(), &f.v1, "mine"))
        .unwrap()
        .artifact
        .version
        .id;

    let kept = f.save("a", &f.v1, "second").unwrap();

    assert_eq!(kept.status, ArtifactSaveStatus::Conflict);
    let draft = kept.artifact.version.id;
    assert_eq!(
        f.check(),
        ChangeCheck::ArtifactStale {
            draft_version_id: draft.clone()
        }
    );
    assert_eq!(f.outcomes(), []);

    let applied = f
        .person
        .apply_artifact_draft("apply", &f.artifact, &draft, &current, None)
        .unwrap();

    assert_eq!(
        f.outcomes(),
        [(
            DiscussionOutcomeKind::Artifact,
            Some(applied.artifact.version.id)
        )]
    );
}

#[test]
fn keeping_a_waiting_draft_apart_is_the_result() {
    let mut f = fixture();
    f.person
        .revise_artifact("mine", &f.artifact, revision(f.dir.path(), &f.v1, "mine"))
        .unwrap();
    let draft = f.save("a", &f.v1, "second").unwrap().artifact.version.id;

    let apart = f
        .person
        .save_artifact_alternative("apart", &f.artifact, &draft, "Checkout alternative")
        .unwrap();

    assert_eq!(
        f.outcomes(),
        [(DiscussionOutcomeKind::Artifact, Some(apart.version.id))]
    );
}

#[test]
fn a_starting_version_the_person_did_not_name_is_refused() {
    let mut f = fixture();
    let current = f
        .person
        .revise_artifact("mine", &f.artifact, revision(f.dir.path(), &f.v1, "mine"))
        .unwrap()
        .artifact
        .version
        .id;

    let refused = f.save("a", &current, "second");

    assert!(refused.is_err());
    assert_eq!(f.versions(), 2);
}

#[test]
fn a_stop_before_the_save_prevents_it_and_one_after_keeps_the_result() {
    let mut stopped = fixture();
    stopped
        .person
        .stop_agent_request(&stopped.request.id)
        .unwrap();
    assert!(stopped.save("a", &stopped.v1, "second").is_err());
    assert_eq!(stopped.versions(), 1);
    assert_eq!(stopped.outcomes(), []);

    let mut saved = fixture();
    saved.save("a", &saved.v1, "second").unwrap();
    saved.person.stop_agent_request(&saved.request.id).unwrap();
    assert!(matches!(saved.check(), ChangeCheck::ArtifactSaved { .. }));
}

#[test]
fn advice_a_helpers_save_and_a_hand_save_fulfil_nothing() {
    let mut f = fixture();
    f.person
        .reply_to_discussion(&f.discussion, None, "Use Check status", Some("Payments"))
        .unwrap();
    let helper = f
        .person
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: "/work/here".into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    let helped = f
        .command_line(&helper.id)
        .revise_artifact(
            "helper",
            &f.artifact,
            revision(f.dir.path(), &f.v1, "helper"),
        )
        .unwrap();
    f.person
        .revise_artifact(
            "mine",
            &f.artifact,
            revision(f.dir.path(), &helped.artifact.version.id, "mine"),
        )
        .unwrap();

    assert_eq!(f.outcomes(), []);
    assert_eq!(f.check(), ChangeCheck::Unchanged);
}

#[test]
fn a_request_names_one_version_of_the_discussions_own_artifact() {
    let mut f = fixture();
    let document = f.person.create_document(Some("Spec"), "Words").unwrap().id;
    let elsewhere = f
        .person
        .start_discussion(&DiscussionSource::document(&document), None, "Here", None)
        .unwrap()
        .id;

    let agent = f.request.agent_id.clone();
    let refused = f.person.request_change(
        NewAgentRequest {
            request_id: "other".into(),
            discussion_id: elsewhere,
            agent_id: agent,
            question: "Revise".into(),
            excluded: Vec::new(),
            chat: NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: "/work/here".into(),
                folder_managed: false,
                links: Vec::new(),
            },
        },
        &ChangeTarget::Artifact {
            id: f.artifact.clone(),
            version_id: f.v1.clone(),
        },
    );

    assert!(matches!(refused, Err(Error::ChangeTargetNotAvailable)));
}

#[test]
fn a_recorded_outcome_travels_and_the_right_to_publish_does_not() {
    let mut devices = Devices::new(&["Desk A", "Desk B"]);
    let directory = devices.desks.directory.path().to_owned();
    let (saved, discussion) = {
        let desk = &mut devices.workspaces[0];
        let (artifact, v1, discussion) = start(desk, &directory);
        let request = ask(desk, &artifact, &v1, &discussion);
        deliver(desk, &request);
        desk.act_for_chat(&request.chat_id).unwrap();
        let saved = desk
            .revise_artifact("a", &artifact, revision(&directory, &v1, "second"))
            .unwrap();
        (saved, discussion)
    };
    devices.sync(0);
    devices.sync(1);

    let other = &devices.workspaces[1];
    let outcomes = other
        .discussion(&discussion, 50, 0)
        .unwrap()
        .discussion
        .outcomes;
    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0].kind, DiscussionOutcomeKind::Artifact);
    assert_eq!(
        outcomes[0].revision.as_deref(),
        Some(saved.artifact.version.id.as_str())
    );
    assert_eq!(other.change_requests(&discussion).unwrap(), []);
    assert_eq!(other.sync_notices().unwrap(), []);
}
