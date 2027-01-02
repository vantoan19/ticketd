//! The record beside a Chat message that carries a Design: what stays through an edit of
//! a queued message and a restore, and which turns may still answer it.

#![allow(clippy::panic, clippy::unwrap_used)] // Test setup and assertions.

use std::fs;
use std::io::Write as _;
use std::path::PathBuf;

use ticketd_core::app_channel::AppCaller;
use ticketd_core::{
    Addressing, AgentChanges, AgentHarness, AgentRequestState, Artifact, ArtifactAttemptReason,
    ArtifactAttemptState, ArtifactPin, ArtifactRevision, ArtifactSource, ArtifactType,
    ChatAttachmentContent, ChatObservation, ChatOwner, ChatSubmissionIntent, ChatTurnOrigin,
    ChatTurnStarter, ChatTurnState, DesignAnswer, DesignChanges, DesignCommand, DesignDraft,
    DesignLookPages, DesignLooking, DesignOpened, DesignOutcome, DesignRequest, DesignSpot,
    DesignTalkBody, DesignTalkQuery, DesignWorkJob, DiscussionSource, Error, FileLocator,
    NewArtifact, NewArtifactMember, NewChat, RunsWith, Workspace,
};
use zip::{ZipWriter, write::SimpleFileOptions};

pub(crate) struct Desk {
    pub(crate) dir: tempfile::TempDir,
    pub(crate) workspace: Workspace,
    pub(crate) chat: String,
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

    fn open_comments(&self, design: &Artifact) -> usize {
        self.workspace
            .discussions(&DiscussionSource::artifact(&design.id), false, 50, 0)
            .unwrap()
            .discussions
            .len()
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
fn a_queued_send_is_not_edited_and_gives_no_right_after_a_restore() {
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
        ..DesignChanges::default()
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

    // Neither held for editing nor replaced: taking it back is the way to change it.
    let held = desk
        .workspace
        .confirm_chat_queue_edit(&desk.chat, &queued.id, "hold")
        .unwrap_err();
    assert!(held.to_string().contains("Take it back"), "{held}");
    assert!(
        desk.workspace
            .save_chat_input_replacing(
                Some("edited"),
                &desk.chat,
                "Make this change, please",
                &[],
                std::slice::from_ref(&queued.id),
            )
            .is_err()
    );

    let requests = desk.workspace.design_requests(&design.id).unwrap().requests;
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].message_id, queued.id);
    assert_eq!(requests[0].state, AgentRequestState::Waiting);
    assert_eq!(requests[0].comments[0].discussion_id, comment);
    let told = desk
        .workspace
        .design_message_context(&desk.chat, &queued.id)
        .unwrap()
        .unwrap();
    assert!(told.contains("Make the total bigger"));
    // An Agent with the tool saves without a question; one without runs the command.
    assert!(told.contains("Use the `ticketd_design` tool when you have it"));
    assert!(told.contains("else run the command"));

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

#[test]
fn a_later_send_into_a_chat_goes_to_the_agent_of_the_one_before() {
    let mut desk = desk();
    let design = desk.artifact("checkout", ArtifactType::Design);
    let agent = desk
        .workspace
        .create_agent(AgentChanges {
            name: Some("Designer".into()),
            runs_with: Some(RunsWith {
                harness: AgentHarness::Codex,
                model: None,
            }),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent
        .id;
    let comments: Vec<String> = ["Make the total bigger", "Say what it costs"]
        .into_iter()
        .map(|words| {
            desk.workspace
                .start_artifact_discussion(
                    &design.id,
                    &design.version.id,
                    "bag.html",
                    &FileLocator::Whole,
                    words,
                    None,
                )
                .unwrap()
                .id
        })
        .collect();
    let changes = |comment: &str, agent_id: Option<String>| DesignChanges {
        artifact_id: design.id.clone(),
        version_id: design.version.id.clone(),
        discussion_ids: vec![comment.to_owned()],
        agent_id,
        ..DesignChanges::default()
    };
    desk.workspace
        .prepare_chat_input("first", &desk.chat, Some(&agent), &[])
        .unwrap();
    desk.workspace
        .prepare_design_changes(
            "first",
            &desk.chat,
            &changes(&comments[0], Some(agent.clone())),
        )
        .unwrap();
    desk.workspace
        .save_chat_input(Some("first"), &desk.chat, "Make this change")
        .unwrap();

    desk.workspace
        .prepare_design_changes("second", &desk.chat, &changes(&comments[1], None))
        .unwrap();
    let message = desk
        .workspace
        .save_chat_input(Some("second"), &desk.chat, "And this one")
        .unwrap();

    let addressing = desk
        .workspace
        .address_chat_input(&desk.chat, &message.id)
        .unwrap();
    assert!(
        matches!(&addressing, Addressing::Addressed(to)
            if to.participant.as_deref().and_then(|id| id.split('/').next()) == Some(agent.as_str())),
        "{addressing:?}"
    );
}

const SCREENS: &str = r#"{"screens":[
    {"id":"bag","title":"Bag","size":{"width":390,"height":844},"file":"bag.html"}]}"#;

/// One Send with one comment, delivered in turn "1" of the Chat.
pub(crate) struct Sent {
    message: String,
    pub(crate) desk: Desk,
    pub(crate) design: Artifact,
    pub(crate) comment: String,
    pub(crate) scratchpad: PathBuf,
    /// The Agent the Chat's sessions answer as, where it is one's Home.
    participant: Option<String>,
}

pub(crate) fn sent() -> Sent {
    delivered(None, false)
}

pub(crate) fn sent_with_two_comments() -> Sent {
    delivered_with_comments(
        None,
        false,
        &FileLocator::Whole,
        &["Make the total bigger", "Show tax separately"],
    )
}

/// One message from the Design: a comment sent, or words typed with nothing waiting.
fn delivered(typed: Option<&str>, home: bool) -> Sent {
    delivered_at(typed, home, &FileLocator::Whole)
}

fn delivered_at(typed: Option<&str>, home: bool, at: &FileLocator) -> Sent {
    delivered_with_comments(typed, home, at, &["Make the total bigger"])
}

fn delivered_with_comments(
    typed: Option<&str>,
    home: bool,
    at: &FileLocator,
    comments: &[&str],
) -> Sent {
    let mut desk = desk();
    let participant = home.then(|| {
        let agent = desk
            .workspace
            .create_agent(AgentChanges {
                name: Some("Designer".into()),
                runs_with: Some(RunsWith {
                    harness: AgentHarness::Codex,
                    model: None,
                }),
                ..AgentChanges::default()
            })
            .unwrap()
            .agent
            .id;
        desk.workspace
            .set_agent_home(&agent, &desk.chat, None)
            .unwrap();
        agent
    });
    let folder = desk.dir.path().join("v1");
    fs::create_dir(&folder).unwrap();
    let members = [
        ("ticketd-design.json", "design", SCREENS),
        ("bag.html", "page", "<p>bag</p>"),
    ]
    .into_iter()
    .map(|(name, role, contents)| {
        let path = folder.join(name);
        fs::write(&path, contents).unwrap();
        NewArtifactMember {
            name: Some(name.into()),
            role: role.into(),
            source: ArtifactSource::Path(path),
        }
    })
    .collect();
    let design = desk
        .workspace
        .save_artifact(
            "design",
            NewArtifact {
                title: "Checkout".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members,
                primary: Some("bag.html".into()),
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap();
    let comments = typed.map_or_else(
        || {
            comments
                .iter()
                .map(|words| {
                    desk.workspace
                        .start_artifact_discussion(
                            &design.id,
                            &design.version.id,
                            "bag.html",
                            at,
                            words,
                            None,
                        )
                        .unwrap()
                        .id
                })
                .collect::<Vec<_>>()
        },
        |_| Vec::new(),
    );
    let count = comments.len();
    let changes = DesignChanges {
        artifact_id: design.id.clone(),
        version_id: design.version.id.clone(),
        discussion_ids: comments,
        words: typed.map(str::to_owned),
        looking: typed
            .filter(|_| *at != FileLocator::Whole)
            .map(|_| DesignLooking {
                spot: Some(DesignSpot {
                    member: "bag.html".into(),
                    locator: at.clone(),
                }),
                ..DesignLooking::default()
            }),
        ..DesignChanges::default()
    };
    desk.workspace
        .prepare_design_changes("send", &desk.chat, &changes)
        .unwrap();
    // Without its message nothing is made.
    assert_eq!(desk.open_comments(&design), count);
    let text = desk
        .workspace
        .design_changes_message("send", &changes)
        .unwrap();
    if let Some(words) = typed {
        assert_eq!(text, words);
    }
    let message = desk
        .workspace
        .save_chat_input(Some("send"), &desk.chat, &text)
        .unwrap();
    let comment = desk.workspace.design_requests(&design.id).unwrap().requests[0].comments[0]
        .discussion_id
        .clone();
    desk.workspace
        .record_chat_submission(
            &desk.chat,
            &message.id,
            "attempt",
            ChatSubmissionIntent::NewTurn,
        )
        .unwrap();
    let scratchpad = desk.dir.path().join("scratchpad");
    fs::create_dir(&scratchpad).unwrap();
    let mut sent = Sent {
        desk,
        design,
        comment,
        scratchpad,
        participant,
        message: message.id.clone(),
    };
    sent.observe(vec![
        ChatObservation::SubmissionAcknowledged {
            attempt_id: "attempt".into(),
        },
        ChatObservation::TurnStarted {
            harness: None,
            native_session_id: None,
            turn_id: "1".into(),
            native_turn_id: None,
            origin: None,
        },
        ChatObservation::SubmissionProcessing {
            attempt_id: "attempt".into(),
            turn_id: "1".into(),
        },
    ]);
    sent
}

impl Sent {
    pub(crate) fn observe(&mut self, observations: Vec<ChatObservation>) {
        self.desk
            .workspace
            .record_chat_observations(&self.desk.chat, observations)
            .unwrap();
    }

    /// A turn that no message started.
    pub(crate) fn start(&mut self, turn: &str, by: ChatTurnStarter) {
        self.observe(vec![ChatObservation::TurnStarted {
            harness: None,
            native_session_id: None,
            turn_id: turn.into(),
            native_turn_id: None,
            origin: Some(ChatTurnOrigin {
                by,
                sub_agent: None,
            }),
        }]);
    }

    pub(crate) fn say_and_end(&mut self, turn: &str, words: &str, state: ChatTurnState) {
        self.end_with_words(turn, Some(words), state);
    }

    fn end_with_words(&mut self, turn: &str, words: Option<&str>, state: ChatTurnState) {
        let mut observations = Vec::new();
        if let Some(words) = words {
            observations.push(ChatObservation::AssistantText {
                message_id: format!("words-{turn}"),
                turn_id: Some(turn.into()),
                owner: ChatOwner::Main,
                text: words.into(),
                complete: true,
            });
        }
        observations.push(ChatObservation::TurnEnded {
            turn_id: turn.into(),
            state,
            detail: None,
            problem: None,
            problem_resets_at: None,
            ending: None,
        });
        self.observe(observations);
        self.desk.workspace.publish_agent_answers().unwrap();
    }

    pub(crate) fn command(
        &mut self,
        turn: &str,
        command: DesignCommand,
    ) -> Result<DesignAnswer, Error> {
        let caller = AppCaller {
            chat_id: self.desk.chat.clone(),
            turn_id: Some(turn.into()),
            participant_id: self.participant.clone(),
            ..AppCaller::default()
        };
        self.desk
            .workspace
            .design_command(command, &caller, &self.scratchpad, &|| Ok(()))
    }

    pub(crate) fn open(&mut self, turn: &str) -> DesignOpened {
        let design = self.design.id.clone();
        match self
            .command(turn, DesignCommand::Open { design, new: None })
            .unwrap()
        {
            DesignAnswer::Open(opened) => *opened,
            other => panic!("expected the Design, got {other:?}"),
        }
    }

    pub(crate) fn save(&mut self, turn: &str) -> Result<DesignAnswer, Error> {
        self.save_as(turn, &format!("save-{turn}"))
    }

    fn save_as(&mut self, turn: &str, request_id: &str) -> Result<DesignAnswer, Error> {
        let design = self.design.id.clone();
        self.command(
            turn,
            DesignCommand::Save {
                design,
                note: None,
                request_id: request_id.into(),
            },
        )
    }

    /// Open the Design in this turn, change its screen and save.
    pub(crate) fn change_and_save(&mut self, turn: &str) {
        let opened = self.open(turn);
        assert!(opened.may_save, "{:?}", opened.why_not);
        fs::write(opened.folder.join("bag.html"), "<p>bigger</p>").unwrap();
        self.save(turn).unwrap();
    }

    fn reply(&mut self, turn: &str, text: &str) -> Result<DesignAnswer, Error> {
        let command = DesignCommand::Reply {
            design: self.design.id.clone(),
            comment: self.comment.clone(),
            text: text.into(),
            request_id: format!("reply-{turn}-{text}"),
        };
        self.command(turn, command)
    }

    /// The person saves a version by hand.
    fn person_saves(&mut self, page: &str) -> Artifact {
        let list = self.desk.dir.path().join("v1/ticketd-design.json");
        let path = self.desk.dir.path().join("by-hand.html");
        fs::write(&path, page).unwrap();
        let current = self.desk.workspace.artifact(&self.design.id, None).unwrap();
        let member = |name: &str, role: &str, path: PathBuf| NewArtifactMember {
            name: Some(name.into()),
            role: role.into(),
            source: ArtifactSource::Path(path),
        };
        self.desk
            .workspace
            .revise_artifact(
                "by-hand",
                &self.design.id,
                ArtifactRevision {
                    expected_version_id: current.current_version_id,
                    members: vec![
                        member("ticketd-design.json", "design", list),
                        member("bag.html", "page", path),
                    ],
                    primary: Some("bag.html".into()),
                    agent: None,
                    note: None,
                },
            )
            .unwrap();
        self.desk.workspace.artifact(&self.design.id, None).unwrap()
    }

    /// Words typed on the Design, delivered in turn `turn`.
    fn says(&mut self, turn: &str, words: &str, version_id: &str) {
        let request = format!("say-{turn}");
        let attempt = format!("attempt-{turn}");
        let changes = DesignChanges {
            artifact_id: self.design.id.clone(),
            version_id: version_id.into(),
            words: Some(words.into()),
            ..DesignChanges::default()
        };
        let chat = self.desk.chat.clone();
        let workspace = &mut self.desk.workspace;
        workspace
            .prepare_design_changes(&request, &chat, &changes)
            .unwrap();
        let text = workspace
            .design_changes_message(&request, &changes)
            .unwrap();
        let message = workspace
            .save_chat_input(Some(&request), &chat, &text)
            .unwrap()
            .id;
        workspace
            .record_chat_submission(&chat, &message, &attempt, ChatSubmissionIntent::NewTurn)
            .unwrap();
        self.observe(vec![
            ChatObservation::SubmissionAcknowledged {
                attempt_id: attempt.clone(),
            },
            ChatObservation::TurnStarted {
                harness: None,
                native_session_id: None,
                turn_id: turn.into(),
                native_turn_id: None,
                origin: None,
            },
            ChatObservation::SubmissionProcessing {
                attempt_id: attempt,
                turn_id: turn.into(),
            },
        ]);
    }

    fn request(&self) -> DesignRequest {
        let mut requests = self
            .desk
            .workspace
            .design_requests(&self.design.id)
            .unwrap()
            .requests;
        assert_eq!(requests.len(), 1);
        requests.remove(0)
    }

    fn said(&self) -> Vec<String> {
        self.desk
            .workspace
            .discussion(&self.comment, 10, 0)
            .unwrap()
            .entries
            .into_iter()
            .skip(1)
            .map(|entry| entry.body)
            .collect()
    }
}

#[test]
fn continue_after_a_limit_saves_replies_and_answers_the_send() {
    let mut sent = sent();
    sent.say_and_end("1", "Working on it", ChatTurnState::Failed);
    assert_eq!(sent.request().state, AgentRequestState::Unanswered);

    sent.start("2", ChatTurnStarter::TicketdContinue);
    assert_eq!(sent.request().state, AgentRequestState::Working);
    sent.change_and_save("2");
    sent.reply("2", "The total is bigger").unwrap();
    sent.say_and_end("2", "Done", ChatTurnState::Completed);

    let request = sent.request();
    assert_eq!(request.state, AgentRequestState::Answered);
    assert_eq!(request.result.unwrap().number, Some(2));
    assert_eq!(sent.said(), ["The total is bigger"]);
}

#[test]
fn a_message_that_joins_the_continued_turn_leaves_the_send_going_on() {
    let mut sent = sent();
    sent.say_and_end("1", "Stopping", ChatTurnState::Interrupted);
    sent.start("2", ChatTurnStarter::TicketdContinue);
    let chat = sent.desk.chat.clone();
    let typed = sent
        .desk
        .workspace
        .save_chat_input(Some("typed"), &chat, "And the footer")
        .unwrap();
    sent.desk
        .workspace
        .record_chat_submission(&chat, &typed.id, "steered", ChatSubmissionIntent::Steer)
        .unwrap();
    sent.observe(vec![
        ChatObservation::SubmissionAcknowledged {
            attempt_id: "steered".into(),
        },
        ChatObservation::SubmissionProcessing {
            attempt_id: "steered".into(),
            turn_id: "2".into(),
        },
    ]);

    assert_eq!(sent.request().state, AgentRequestState::Working);
    assert_eq!(sent.held(), []);
    sent.say_and_end("2", "Done", ChatTurnState::Completed);
    assert_eq!(sent.request().state, AgentRequestState::Answered);
}

#[test]
fn stop_refuses_a_late_save_and_continue_allows_it_again() {
    let mut sent = sent();
    sent.open("1");
    sent.say_and_end("1", "Stopping", ChatTurnState::Interrupted);
    assert_eq!(sent.request().state, AgentRequestState::Stopped);
    assert!(sent.save("1").is_err());

    sent.start("2", ChatTurnStarter::TicketdContinue);
    sent.change_and_save("2");
    sent.say_and_end("2", "I made the total bigger.", ChatTurnState::Completed);

    // No reply of its own, so the continued turn's last words answer the comment.
    assert_eq!(sent.said(), ["I made the total bigger."]);
}

#[test]
fn nothing_the_harness_starts_after_stop_may_save() {
    let mut sent = sent();
    sent.say_and_end("1", "Stopping", ChatTurnState::Interrupted);

    sent.start("2", ChatTurnStarter::Harness);

    let opened = sent.open("2");
    assert!(!opened.may_save);
    assert!(sent.save("2").is_err());
    assert_eq!(sent.request().state, AgentRequestState::Stopped);
}

#[test]
fn a_woken_turn_saves_and_gives_the_comment_its_own_reply() {
    let mut sent = sent();
    sent.say_and_end("1", "My helpers are on it.", ChatTurnState::Completed);
    assert_eq!(sent.said(), ["My helpers are on it."]);
    assert!(sent.request().comments[0].general);

    sent.start("2", ChatTurnStarter::Ticketd);
    sent.change_and_save("2");
    sent.reply("2", "The total is bigger").unwrap();
    assert!(sent.reply("2", "And blue").is_err());
    sent.say_and_end("2", "All done.", ChatTurnState::Completed);

    // The reply is the comment's own now, and no second general answer follows.
    assert_eq!(
        sent.said(),
        ["My helpers are on it.", "The total is bigger"]
    );
    assert!(!sent.request().comments[0].general);
}

fn on_a_part(screen: &str) -> FileLocator {
    FileLocator::Design {
        screen: screen.into(),
        state: None,
        flow: None,
        step: None,
        title: "Bag".into(),
        words: "Pay".into(),
        selector: None,
        control: true,
        x: 1_000,
        y: 5_000,
        width: 5_000,
        height: 500,
        wish: None,
    }
}

#[test]
fn the_message_says_which_part_and_screen_each_comment_is_about() {
    let mut desk = desk();
    let design = desk.artifact("checkout", ArtifactType::Design);
    let on = |words: &str| match on_a_part("bag") {
        FileLocator::Design {
            screen,
            title,
            x,
            y,
            width,
            height,
            ..
        } => FileLocator::Design {
            screen,
            state: None,
            flow: None,
            step: None,
            title,
            selector: None,
            words: words.into(),
            control: false,
            x,
            y,
            width,
            height,
            wish: None,
        },
        _ => unreachable!(),
    };
    let discussion_ids: Vec<String> = [
        (on("Pay"), "Too small"),
        (on("Whole screen"), "Too busy"),
        (on("Area"), "Too empty"),
        (FileLocator::Whole, "Too slow"),
    ]
    .into_iter()
    .map(|(at, said)| {
        desk.workspace
            .start_artifact_discussion(&design.id, &design.version.id, "bag.html", &at, said, None)
            .unwrap()
            .id
    })
    .collect();
    let mut changes = DesignChanges {
        artifact_id: design.id.clone(),
        version_id: design.version.id.clone(),
        discussion_ids: discussion_ids.clone(),
        ..DesignChanges::default()
    };
    desk.workspace
        .prepare_design_changes("send", &desk.chat, &changes)
        .unwrap();
    let text = desk
        .workspace
        .design_changes_message("send", &changes)
        .unwrap();
    assert_eq!(
        text,
        "Make these 4 changes to Checkout v1:\n1. Too small (Pay, Bag)\n2. Too busy (Bag)\n\
         3. Too empty (an area of Bag)\n- Too slow"
    );
    desk.workspace
        .save_chat_input(Some("send"), &desk.chat, &text)
        .unwrap();

    // Sent again without a comment closed since, the others keep theirs.
    desk.workspace
        .set_discussion_resolved(&discussion_ids[0], true)
        .unwrap();
    changes = DesignChanges {
        artifact_id: design.id.clone(),
        version_id: design.version.id.clone(),
        again: Some("send".into()),
        ..DesignChanges::default()
    };
    assert_eq!(
        desk.workspace
            .design_changes_message("again", &changes)
            .unwrap(),
        "Make these 3 changes to Checkout v1:\n2. Too busy (Bag)\n\
         3. Too empty (an area of Bag)\n- Too slow"
    );
}

#[test]
fn an_agent_is_told_places_in_pixels_or_as_a_share_of_the_screen() {
    // The list says Bag is 390 by 844 pixels, and nothing about a screen it no longer has.
    for (screen, place) in [
        ("bag", "at 39,422 px, size 195 × 42 px"),
        ("gone", "at 10%,50% of the screen, size 50% × 5% of it"),
    ] {
        let mut sent = delivered_at(None, false, &on_a_part(screen));
        let told = sent
            .desk
            .workspace
            .design_message_context(&sent.desk.chat, &sent.message)
            .unwrap()
            .unwrap();
        assert!(told.contains(place), "{told}");
        let opened = sent.open("1");
        assert_eq!(opened.asked[0].place.as_deref(), Some(place));
    }
}

#[test]
fn words_typed_on_the_canvas_are_a_comment_that_closes_with_the_answer() {
    let mut sent = delivered(Some("Let people pay later"), false);
    assert_eq!(sent.desk.open_comments(&sent.design), 1);
    let opened = sent.open("1");
    assert!(opened.asked.is_empty());
    assert!(opened.answer_note.unwrap().contains("end of your turn"));
    let line = sent
        .desk
        .workspace
        .design_sent_lines(&sent.desk.chat)
        .unwrap()
        .remove(0)
        .line;
    assert_eq!(line, "Whole Design");

    sent.change_and_save("1");
    sent.say_and_end("1", "Added Pay later.", ChatTurnState::Completed);

    let request = sent.request();
    assert!(request.ask);
    assert_eq!(request.state, AgentRequestState::Answered);
    assert_eq!(request.result.unwrap().number, Some(2));
    assert_eq!(sent.desk.open_comments(&sent.design), 0);
}

#[test]
fn words_about_a_selected_part_keep_the_context_without_taking_a_pin_number() {
    let at = on_a_part("bag");
    let mut sent = delivered_at(Some("Let people pay later"), false, &at);
    let workspace = &mut sent.desk.workspace;
    let discussion = workspace
        .discussion(&sent.comment, 10, 0)
        .unwrap()
        .discussion;
    assert_eq!(discussion.file.unwrap().pinned.locator, FileLocator::Whole);

    let context = workspace
        .design_message_context(&sent.desk.chat, &sent.message)
        .unwrap()
        .unwrap();
    assert!(context.contains("at 39,422 px"), "{context}");

    let real_comment = workspace
        .start_artifact_discussion(
            &sent.design.id,
            &sent.design.version.id,
            "bag.html",
            &at,
            "Make the button larger",
            None,
        )
        .unwrap();
    let numbers = workspace.design_comment_numbers(&sent.design.id).unwrap();
    assert!(!numbers.contains_key(&sent.comment));
    assert_eq!(numbers[&real_comment.id], 1);
}

#[test]
fn plain_words_count_once_beside_the_open_comments_in_discussion() {
    let mut sent = delivered(Some("Let people pay later"), false);
    sent.desk
        .workspace
        .start_artifact_discussion(
            &sent.design.id,
            &sent.design.version.id,
            "bag.html",
            &on_a_part("bag"),
            "Make the button larger",
            None,
        )
        .unwrap();
    let open = |sent: &Sent| {
        sent.desk
            .workspace
            .design_conversation(&ticketd_core::DesignTalkQuery {
                artifact_id: sent.design.id.clone(),
                ..Default::default()
            })
            .unwrap()
            .open
    };
    assert_eq!(open(&sent), 2);
    sent.say_and_end("1", "It is possible.", ChatTurnState::Completed);
    assert_eq!(open(&sent), 1);
}

#[test]
fn a_stopped_ask_stays_open() {
    let mut sent = delivered(Some("Let people pay later"), false);
    sent.say_and_end("1", "Stopping", ChatTurnState::Interrupted);
    assert_eq!(sent.request().state, AgentRequestState::Stopped);
    assert_eq!(sent.desk.open_comments(&sent.design), 1);
}

#[test]
fn the_agent_of_a_home_chat_saves_what_was_asked_there() {
    let mut sent = delivered(None, true);
    sent.change_and_save("1");
    sent.reply("1", "The total is bigger").unwrap();
    assert_eq!(sent.request().result.unwrap().number, Some(2));
}

#[test]
fn a_turn_that_answers_an_ask_goes_on_from_the_version_it_saved() {
    let mut sent = delivered(Some("Let people pay later"), false);
    sent.change_and_save("1");

    let opened = sent.open("1");
    fs::write(opened.folder.join("bag.html"), "<p>biggest</p>").unwrap();
    let saved = sent.save_as("1", "again").unwrap();

    let DesignAnswer::Save(saved) = saved else {
        panic!("expected a save, got {saved:?}");
    };
    assert_eq!(saved.outcome, DesignOutcome::Saved, "{}", saved.note);
    assert_eq!(saved.version.unwrap().number, 3);
}

impl Sent {
    fn work(&self) -> Vec<DesignWorkJob> {
        self.desk
            .workspace
            .design_work(&self.design.id)
            .unwrap()
            .jobs
    }
}

#[test]
fn work_on_a_design_names_its_chat_words_and_screens_as_they_are_handed_over() {
    let mut sent = sent();

    let jobs = sent.work();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].chat_id, sent.desk.chat);
    assert_eq!(jobs[0].state, AgentRequestState::Working);
    assert_eq!(jobs[0].turn_id.as_deref(), Some("1"));
    assert!(jobs[0].since.is_some());
    assert_eq!(jobs[0].words, ["Make the total bigger"]);
    assert_eq!(jobs[0].comments, [sent.comment.clone()]);
    assert_eq!(jobs[0].turn_state, Some(ChatTurnState::Active));
    // The comment is on the whole Design, so no screen is guessed.
    assert_eq!(jobs[0].screens, Vec::<String>::new());

    let opened = sent.open("1");
    fs::write(opened.folder.join("bag.html"), "<p>bigger</p>").unwrap();
    sent.desk
        .workspace
        .take_over_design_copies(&sent.scratchpad);

    let job = sent.work().remove(0);
    assert_eq!(job.handed, ["bag"]);
    assert_eq!(job.screens, ["bag"]);
    assert!(job.attempt_id.is_some());

    sent.say_and_end("1", "Stopping", ChatTurnState::Interrupted);
    let stopped = sent.work().remove(0);
    assert_eq!(stopped.state, AgentRequestState::Stopped);
    // What was made is still shown.
    assert_eq!(stopped.handed, ["bag"]);
}

#[test]
fn screens_are_not_named_for_a_file_they_only_share() {
    let mut sent = sent();
    let opened = sent.open("1");
    let list = r#"{"screens":[
        {"id":"bag","title":"Bag","size":{"width":390,"height":844},"file":"bag.html"},
        {"id":"pay","title":"Pay","size":{"width":390,"height":844},"file":"bag.html","hash":"pay"}]}"#;
    fs::write(opened.folder.join("ticketd-design.json"), list).unwrap();
    fs::write(opened.folder.join("bag.html"), "<p>bigger</p>").unwrap();
    sent.desk
        .workspace
        .take_over_design_copies(&sent.scratchpad);

    let job = sent.work().remove(0);
    assert_eq!(job.handed, ["bag", "pay"]);
    // The comment is on the whole Design, and one File holds both screens.
    assert_eq!(job.screens, Vec::<String>::new());
}

#[test]
fn a_stop_in_the_chat_ends_the_unfinished_version_and_continue_goes_on() {
    let mut sent = sent();
    sent.open("1");
    let attempt = sent.work().remove(0).attempt_id.unwrap();

    sent.say_and_end("1", "Stopping", ChatTurnState::Interrupted);
    sent.desk
        .workspace
        .stop_chat_attempts(&sent.desk.chat, "1")
        .unwrap();

    let ended = sent.desk.workspace.stop_artifact_attempt(&attempt).unwrap();
    assert_eq!(ended.state, ArtifactAttemptState::Unfinished);
    assert_eq!(ended.reason, Some(ArtifactAttemptReason::Stopped));

    sent.start("2", ChatTurnStarter::TicketdContinue);
    sent.change_and_save("2");
}

#[test]
fn a_request_that_changed_nothing_says_so_with_the_agents_words() {
    let mut sent = sent();
    sent.open("1");
    sent.save("1").unwrap();
    sent.say_and_end("1", "The total is already big.", ChatTurnState::Completed);

    let job = sent.work().remove(0);
    assert_eq!(job.state, AgentRequestState::Answered);
    assert!(job.unchanged);
    assert_eq!(job.answer.as_deref(), Some("The total is already big."));
    assert!(job.handed.is_empty());
}

#[test]
fn a_request_made_during_the_work_waits_behind_it() {
    let mut sent = sent();
    let next = sent
        .desk
        .workspace
        .start_artifact_discussion(
            &sent.design.id,
            &sent.design.version.id,
            "bag.html",
            &FileLocator::Whole,
            "Let people pay later",
            None,
        )
        .unwrap()
        .id;
    sent.desk
        .workspace
        .prepare_design_changes(
            "next",
            &sent.desk.chat,
            &DesignChanges {
                artifact_id: sent.design.id.clone(),
                version_id: sent.design.version.id.clone(),
                discussion_ids: vec![next],
                agent_id: None,
                words: None,
                looking: None,
                answers: None,
                again: None,
            },
        )
        .unwrap();
    let queued = sent
        .desk
        .workspace
        .save_chat_input(Some("next"), &sent.desk.chat, "Then this")
        .unwrap();

    let jobs = sent.work();
    assert_eq!(jobs.len(), 2);
    assert_eq!(jobs[1].state, AgentRequestState::Waiting);
    assert_eq!(jobs[1].message_id.as_deref(), Some(queued.id.as_str()));
    assert_eq!(jobs[1].words, ["Let people pay later"]);
    assert_eq!(jobs[1].turn_id, None);

    // Taken back, it is gone.
    sent.desk
        .workspace
        .withdraw_chat_input(&sent.desk.chat, &queued.id)
        .unwrap();
    assert_eq!(sent.work().len(), 1);
}

#[test]
fn stopping_only_the_unfinished_version_also_stops_the_turn_that_writes_it() {
    let mut sent = sent();
    sent.open("1");
    let attempt = sent.work().remove(0).attempt_id.unwrap();

    sent.desk.workspace.stop_artifact_attempt(&attempt).unwrap();

    let refused = sent.save("1").unwrap_err().to_string();
    assert!(
        refused.contains("the person stopped this request"),
        "{refused}"
    );
    assert!(!sent.open("1").may_save);
    assert!(sent.save("1").is_err());
    assert!(sent.reply("1", "Done").is_err());

    // What the harness starts by itself goes on with the stopped turn.
    sent.say_and_end("1", "Stopping", ChatTurnState::Completed);
    sent.start("2", ChatTurnStarter::Harness);
    assert!(!sent.open("2").may_save);

    sent.say_and_end("2", "Waiting", ChatTurnState::Completed);
    sent.start("3", ChatTurnStarter::TicketdContinue);
    sent.change_and_save("3");
}

impl Sent {
    /// Queue a Send of one more comment on the version the person looked at first.
    fn queue(&mut self, request_id: &str, words: &str) -> String {
        let design = self.design.clone();
        let chat = self.desk.chat.clone();
        self.desk.send_comment(&design, &chat, request_id, words)
    }

    /// Deliver a queued message as a turn of its own.
    fn deliver(&mut self, message_id: &str, turn: &str) {
        let chat = self.desk.chat.clone();
        self.desk.deliver(&chat, message_id, turn);
    }

    /// The person saves a version by their own hand.
    fn save_by_hand(&mut self) {
        let path = self.desk.dir.path().join("hand.html");
        fs::write(&path, "<p>by hand</p>").unwrap();
        let screens = self.desk.dir.path().join("v1/ticketd-design.json");
        let current = self.desk.workspace.artifact(&self.design.id, None).unwrap();
        let members = [
            ("ticketd-design.json", "design", screens),
            ("bag.html", "page", path),
        ]
        .into_iter()
        .map(|(name, role, path)| NewArtifactMember {
            name: Some(name.into()),
            role: role.into(),
            source: ArtifactSource::Path(path),
        })
        .collect();
        self.desk
            .workspace
            .revise_artifact(
                "by-hand",
                &self.design.id,
                ArtifactRevision {
                    expected_version_id: current.current_version_id,
                    members,
                    primary: Some("bag.html".into()),
                    agent: None,
                    note: None,
                },
            )
            .unwrap();
    }

    /// Open, change the screen to `page` and save: the outcome and what number it made.
    fn change_to(&mut self, turn: &str, page: &str) -> (DesignOutcome, Option<u32>) {
        let opened = self.open(turn);
        fs::write(opened.folder.join("bag.html"), page).unwrap();
        self.saved(turn)
    }

    fn saved(&mut self, turn: &str) -> (DesignOutcome, Option<u32>) {
        match self.save(turn).unwrap() {
            DesignAnswer::Save(saved) => (saved.outcome, saved.version.map(|v| v.number)),
            other => panic!("expected a save, got {other:?}"),
        }
    }
}

impl Desk {
    /// A Send of one new comment on `design` into `chat`: the queued message.
    fn send_comment(
        &mut self,
        design: &Artifact,
        chat: &str,
        request_id: &str,
        words: &str,
    ) -> String {
        let comment = self
            .workspace
            .start_artifact_discussion(
                &design.id,
                &design.version.id,
                "bag.html",
                &FileLocator::Whole,
                words,
                None,
            )
            .unwrap()
            .id;
        let changes = DesignChanges {
            artifact_id: design.id.clone(),
            version_id: design.version.id.clone(),
            discussion_ids: vec![comment],
            ..DesignChanges::default()
        };
        self.workspace
            .prepare_design_changes(request_id, chat, &changes)
            .unwrap();
        self.workspace
            .save_chat_input(Some(request_id), chat, words)
            .unwrap()
            .id
    }

    fn deliver(&mut self, chat: &str, message_id: &str, turn: &str) {
        let attempt_id = format!("attempt-{turn}");
        self.workspace
            .record_chat_submission(chat, message_id, &attempt_id, ChatSubmissionIntent::NewTurn)
            .unwrap();
        self.workspace
            .record_chat_observations(
                chat,
                vec![
                    ChatObservation::SubmissionAcknowledged {
                        attempt_id: attempt_id.clone(),
                    },
                    ChatObservation::TurnStarted {
                        harness: None,
                        native_session_id: None,
                        turn_id: turn.into(),
                        native_turn_id: None,
                        origin: None,
                    },
                    ChatObservation::SubmissionProcessing {
                        attempt_id,
                        turn_id: turn.into(),
                    },
                ],
            )
            .unwrap();
    }
}

#[test]
fn a_queued_request_goes_on_from_what_the_same_chat_saved_meanwhile() {
    let mut sent = sent();
    let second = sent.queue("second", "Say what it costs");
    let dropped = sent.queue("third", "Never mind this");
    let chat = sent.desk.chat.clone();
    sent.desk
        .workspace
        .withdraw_chat_input(&chat, &dropped)
        .unwrap();
    sent.change_and_save("1");
    sent.say_and_end("1", "Done", ChatTurnState::Completed);

    let told = sent
        .desk
        .workspace
        .design_message_context(&chat, &second)
        .unwrap()
        .unwrap();
    assert!(told.contains("You have saved version 2 since"), "{told}");
    sent.deliver(&second, "2");
    let opened = sent.open("2");
    assert_eq!(opened.starts_from.as_ref().unwrap().number, 2);
    assert_eq!(opened.current, None);
    assert_eq!(
        fs::read_to_string(opened.folder.join("bag.html")).unwrap(),
        "<p>bigger</p>"
    );
    assert_eq!(
        sent.change_to("2", "<p>bigger, with a price</p>"),
        (DesignOutcome::Saved, Some(3))
    );
}

#[test]
fn a_hand_edit_between_two_requests_leaves_the_choice_to_the_person() {
    let mut sent = sent();
    let second = sent.queue("second", "Say what it costs");
    sent.change_and_save("1");
    sent.say_and_end("1", "Done", ChatTurnState::Completed);
    sent.save_by_hand();

    sent.deliver(&second, "2");
    assert_eq!(sent.open("2").starts_from.unwrap().number, 1);
    assert_eq!(
        sent.change_to("2", "<p>priced</p>").0,
        DesignOutcome::PersonDecides
    );
}

#[test]
fn a_hand_edit_during_the_turn_leaves_the_choice_to_the_person() {
    let mut sent = sent();
    let second = sent.queue("second", "Say what it costs");
    sent.change_and_save("1");
    sent.say_and_end("1", "Done", ChatTurnState::Completed);

    sent.deliver(&second, "2");
    let opened = sent.open("2");
    sent.save_by_hand();
    fs::write(opened.folder.join("bag.html"), "<p>priced</p>").unwrap();
    assert_eq!(sent.saved("2").0, DesignOutcome::PersonDecides);
}

#[test]
fn a_version_of_another_chat_leaves_the_choice_to_the_person() {
    let mut sent = sent();
    let second = sent.queue("second", "Say what it costs");
    sent.say_and_end("1", "Nothing yet", ChatTurnState::Completed);

    let first = std::mem::take(&mut sent.desk.chat);
    let other = sent
        .desk
        .workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: sent.desk.dir.path().to_str().unwrap().into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap()
        .id;
    sent.desk.chat = other;
    let theirs = sent.queue("theirs", "Make it blue");
    sent.deliver(&theirs, "other");
    sent.change_and_save("other");
    sent.desk.chat = first;

    sent.deliver(&second, "2");
    assert_eq!(sent.open("2").starts_from.unwrap().number, 1);
    assert_eq!(
        sent.change_to("2", "<p>priced</p>").0,
        DesignOutcome::PersonDecides
    );
}

impl Sent {
    fn held(&self) -> Vec<(String, String)> {
        self.desk
            .workspace
            .design_requests(&self.design.id)
            .unwrap()
            .held
            .into_iter()
            .map(|held| (held.discussion_id, held.words))
            .collect()
    }
}

#[test]
fn a_request_without_a_result_gives_its_comments_back() {
    let mut sent = sent();
    assert_eq!(sent.held(), []);
    sent.say_and_end("1", "I hit a limit", ChatTurnState::Failed);

    let back = [(sent.comment.clone(), "Make the total bigger".to_owned())];
    assert_eq!(sent.held(), back);

    // They go along with the next Send, and are not held while it is on its way.
    let changes = DesignChanges {
        artifact_id: sent.design.id.clone(),
        version_id: sent.design.version.id.clone(),
        discussion_ids: vec![sent.comment.clone()],
        ..DesignChanges::default()
    };
    sent.desk
        .workspace
        .prepare_design_changes("again", &sent.desk.chat, &changes)
        .unwrap();
    let again = sent
        .desk
        .workspace
        .save_chat_input(Some("again"), &sent.desk.chat, "Once more")
        .unwrap()
        .id;
    assert_eq!(sent.held(), []);

    // A request that ends with an answer is done with them.
    sent.deliver(&again, "2");
    sent.say_and_end("2", "The total is already big.", ChatTurnState::Completed);
    assert_eq!(sent.held(), []);
}

#[test]
fn a_reply_that_goes_again_carries_its_own_words_not_the_comments_first() {
    let mut sent = sent();
    sent.say_and_end("1", "Done", ChatTurnState::Completed);
    let reply = DesignDraft {
        artifact_id: sent.design.id.clone(),
        version_id: sent.design.version.id.clone(),
        discussion_id: Some(sent.comment.clone()),
        spot: None,
        words: "No, make it blue".into(),
        note: false,
        revision: 0,
    };
    sent.desk.workspace.keep_design_comment(&reply).unwrap();
    let replied = sent.send_again("reply");
    sent.deliver(&replied, "2");
    sent.say_and_end("2", "I hit a limit", ChatTurnState::Failed);

    sent.send_again("once-more");

    let text = sent.text_of("once-more");
    assert!(text.contains("No, make it blue"), "{text}");
    assert!(!text.contains("Make the total bigger"), "{text}");
}

impl Sent {
    /// A fresh Send of the one comment: the queued message.
    fn send_again(&mut self, request_id: &str) -> String {
        let changes = DesignChanges {
            artifact_id: self.design.id.clone(),
            version_id: self.design.version.id.clone(),
            discussion_ids: vec![self.comment.clone()],
            ..DesignChanges::default()
        };
        self.desk
            .post(request_id, &self.desk.chat.clone(), &changes)
    }

    fn text_of(&self, request_id: &str) -> String {
        let changes = DesignChanges {
            artifact_id: self.design.id.clone(),
            version_id: self.design.version.id.clone(),
            discussion_ids: vec![self.comment.clone()],
            ..DesignChanges::default()
        };
        self.desk
            .workspace
            .design_changes_message(request_id, &changes)
            .unwrap()
    }
}

impl Desk {
    /// Send as the app does: the record, then the message that carries it.
    fn post(&mut self, request_id: &str, chat: &str, changes: &DesignChanges) -> String {
        self.workspace
            .prepare_design_changes(request_id, chat, changes)
            .unwrap();
        let text = self
            .workspace
            .design_changes_message(request_id, changes)
            .unwrap();
        self.workspace
            .save_chat_input(Some(request_id), chat, &text)
            .unwrap()
            .id
    }
}

impl Desk {
    /// The same Send once more, as "Try again" and "Choose another" do.
    fn again(&mut self, from: &str, request_id: &str, chat: &str, design: &Artifact) -> String {
        let changes = DesignChanges {
            artifact_id: design.id.clone(),
            version_id: design.version.id.clone(),
            again: Some(from.into()),
            ..DesignChanges::default()
        };
        self.workspace
            .prepare_design_changes(request_id, chat, &changes)
            .unwrap();
        let text = self
            .workspace
            .design_changes_message(request_id, &changes)
            .unwrap();
        let files = self
            .workspace
            .design_again_files(request_id, &changes)
            .unwrap();
        self.workspace
            .save_chat_input_replacing(Some(request_id), chat, &text, &files, &[])
            .unwrap()
            .id
    }

    fn other_chat(&mut self) -> String {
        let folder = self.dir.path().to_str().unwrap().into();
        self.workspace
            .create_chat(
                None,
                NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: folder,
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap()
            .id
    }

    fn queued(&self, chat: &str) -> Vec<(String, String, usize)> {
        self.workspace
            .chat_queue(chat)
            .unwrap()
            .into_iter()
            .map(|message| (message.id, message.text, message.attachments.len()))
            .collect()
    }
}

#[test]
fn a_held_send_goes_elsewhere_whole_and_leaves_the_queue_it_waited_in() {
    let mut desk = desk();
    let design = desk.artifact("checkout", ArtifactType::Design);
    let chat = desk.chat.clone();
    let comment = desk
        .workspace
        .keep_design_comment(&DesignDraft {
            artifact_id: design.id.clone(),
            version_id: design.version.id.clone(),
            discussion_id: None,
            spot: Some(DesignSpot {
                member: "bag.html".into(),
                locator: FileLocator::Whole,
            }),
            words: "Make the total bigger".into(),
            note: false,
            revision: 0,
        })
        .unwrap()
        .discussion_id;
    let changes = DesignChanges {
        artifact_id: design.id.clone(),
        version_id: design.version.id.clone(),
        discussion_ids: vec![comment.clone()],
        words: Some("Like the picture".into()),
        ..DesignChanges::default()
    };
    desk.workspace
        .prepare_design_changes("send", &chat, &changes)
        .unwrap();
    let text = desk
        .workspace
        .design_changes_message("send", &changes)
        .unwrap();
    let picture =
        ChatAttachmentContent::from_data_url("sketch.txt", "data:text/plain;base64,c2tldGNo", 100)
            .unwrap();
    desk.workspace
        .save_chat_input_replacing(Some("send"), &chat, &text, &[picture], &[])
        .unwrap();

    let other = desk.other_chat();
    let moved = desk.again("send", "moved", &other, &design);

    assert_eq!(desk.queued(&chat), []);
    assert_eq!(desk.queued(&other), [(moved.clone(), text, 1)]);
    let [request] = desk
        .workspace
        .design_requests(&design.id)
        .unwrap()
        .requests
        .try_into()
        .unwrap();
    assert_eq!(
        (request.message_id, request.chat_id),
        (moved.clone(), other)
    );
    // The comment still waits, on its way with the new message.
    let [waiting] = desk
        .workspace
        .design_waiting(&design.id)
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(waiting.discussion_id, comment);
    assert!(waiting.sending.is_some());
}

#[test]
fn an_answer_goes_again_as_that_answer_and_taking_the_old_one_keeps_it_answered() {
    let mut desk = desk();
    let design = desk.artifact("checkout", ArtifactType::Design);
    let chat = desk.chat.clone();
    let changes = DesignChanges {
        artifact_id: design.id.clone(),
        version_id: design.version.id.clone(),
        words: Some("Let people pay later".into()),
        ..DesignChanges::default()
    };
    desk.post("ask", &chat, &changes);

    let other = desk.other_chat();
    let moved = desk.again("ask", "moved", &other, &design);

    // Typed words stay typed words, and their comment did not go with the old message.
    assert_eq!(
        desk.queued(&other),
        [(moved, "Let people pay later".to_owned(), 0)]
    );
    assert_eq!(desk.open_comments(&design), 1);
    let [request] = desk
        .workspace
        .design_requests(&design.id)
        .unwrap()
        .requests
        .try_into()
        .unwrap();
    assert!(request.ask && request.again);
}

#[test]
fn a_comment_closed_in_the_meantime_is_not_sent_again() {
    let mut sent = sent();
    sent.say_and_end("1", "I hit a limit", ChatTurnState::Failed);
    assert!(sent.request().again);

    sent.desk
        .workspace
        .set_discussion_resolved(&sent.comment, true)
        .unwrap();

    assert!(!sent.request().again);
    let changes = DesignChanges {
        artifact_id: sent.design.id.clone(),
        version_id: sent.design.version.id.clone(),
        again: Some("send".into()),
        ..DesignChanges::default()
    };
    let chat = sent.desk.chat.clone();
    assert!(
        sent.desk
            .workspace
            .prepare_design_changes("again", &chat, &changes)
            .is_err()
    );
}

#[test]
fn typed_words_taken_back_while_they_wait_leave_no_comment() {
    let mut desk = desk();
    let design = desk.artifact("checkout", ArtifactType::Design);
    let changes = DesignChanges {
        artifact_id: design.id.clone(),
        version_id: design.version.id.clone(),
        words: Some("Let people pay later".into()),
        ..DesignChanges::default()
    };
    desk.workspace
        .prepare_design_changes("ask", &desk.chat, &changes)
        .unwrap();
    let queued = desk
        .workspace
        .save_chat_input(Some("ask"), &desk.chat, "Let people pay later")
        .unwrap();
    assert_eq!(desk.open_comments(&design), 1);

    desk.workspace
        .withdraw_chat_input(&desk.chat, &queued.id)
        .unwrap();

    // Nothing reached anybody: not open, and not among the resolved either.
    let left = desk
        .workspace
        .discussions(&DiscussionSource::artifact(&design.id), true, 50, 0)
        .unwrap()
        .discussions;
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn an_answer_to_typed_words_without_a_change_keeps_what_was_said() {
    let mut sent = delivered(Some("Do the card fields have labels?"), false);

    sent.say_and_end("1", "They already do.", ChatTurnState::Completed);

    let request = sent.request();
    assert_eq!(request.state, AgentRequestState::Answered);
    assert_eq!(request.result.unwrap().number, None);
    assert_eq!(request.answer.as_deref(), Some("They already do."));
}

#[test]
fn a_question_can_finish_a_plain_ask_without_final_words() {
    for (typed, final_words) in [
        (Some("Review Card declined"), None),
        (
            Some("Review Card declined"),
            Some("I need that detail before I can review it."),
        ),
        (None, None),
    ] {
        let mut sent = delivered(typed, false);
        let opened = sent.open("1");
        let question = "Should a declined card keep the address?";
        let DesignAnswer::Ask(asked) = sent
            .command(
                "1",
                DesignCommand::Ask {
                    design: sent.design.id.clone(),
                    question: question.into(),
                    screen: Some(opened.screens[0].id.clone()),
                    part: None,
                    answers: vec!["Keep it".into(), "Clear it".into()],
                    request_id: "follow-up-question".into(),
                },
            )
            .unwrap()
        else {
            panic!("expected a Design question");
        };
        sent.end_with_words("1", final_words, ChatTurnState::Completed);
        let request = sent.request();
        if typed.is_none() {
            assert_eq!(request.state, AgentRequestState::Unanswered);
            assert!(request.again);
            continue;
        }
        assert_eq!(request.state, AgentRequestState::Answered);
        assert!(!request.again);
        assert_eq!(request.answer.as_deref(), final_words);

        // A separate turn cannot use the open question as its own answer.
        let base = sent.design.version.id.clone();
        sent.says("2", "What about the address field?", &base);
        sent.end_with_words("2", None, ChatTurnState::Completed);
        let workspace = &sent.desk.workspace;
        let requests = workspace.design_requests(&sent.design.id).unwrap().requests;
        assert_eq!(requests[1].state, AgentRequestState::Unanswered);
        assert!(requests[1].again);

        let page = workspace
            .design_conversation(&DesignTalkQuery {
                artifact_id: sent.design.id.clone(),
                ..DesignTalkQuery::default()
            })
            .unwrap();
        let messages: Vec<_> = page
            .entries
            .into_iter()
            .filter_map(|entry| match entry.body {
                DesignTalkBody::Message { message } => Some(message),
                _ => None,
            })
            .collect();
        let original = messages
            .iter()
            .find(|message| message.request_id.as_deref() == Some("send"))
            .unwrap();
        assert_eq!(original.state, Some(AgentRequestState::Answered));
        let answer = original.answer.as_ref().unwrap();
        assert_eq!(answer.text.as_deref(), final_words);
        let shown_question = answer.question.as_ref().unwrap();
        assert_eq!(shown_question.discussion_id, asked.comment);
        assert_eq!(shown_question.question, question);
        assert!(shown_question.open);
    }
}

#[test]
fn a_design_saved_from_the_command_line_here_has_no_chat_to_miss() {
    let desk = desk();
    let path = desk.dir.path().join("workspace.sqlite3");
    let source = desk.dir.path().join("cli.html");
    fs::write(&source, "<p>cli</p>").unwrap();
    let mut cli = Workspace::open(path).unwrap();
    cli.act_from_command_line().unwrap();
    let design = cli
        .save_artifact(
            "cli",
            NewArtifact {
                title: "From the command line".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members: vec![NewArtifactMember {
                    name: Some("cli.html".into()),
                    role: "page".into(),
                    source: ArtifactSource::Path(source),
                }],
                primary: None,
                agent: Some("Codex".into()),
                alternative_of: None,
                note: None,
            },
        )
        .unwrap();

    let found = desk.workspace.design_answerers(&design.id).unwrap();

    assert_eq!(found.away, None);
}

#[test]
fn comments_answered_without_opening_the_design_changed_nothing() {
    let mut sent = sent();

    sent.say_and_end("1", "The total is big enough.", ChatTurnState::Completed);

    let job = sent.work().remove(0);
    assert!(job.unchanged);
    assert_eq!(job.answer.as_deref(), Some("The total is big enough."));
}

#[test]
fn an_older_unfinished_version_is_not_read_after_a_later_save() {
    let mut sent = sent();
    let opened = sent.open("1");
    let older = opened.attempt_id.unwrap();
    fs::write(opened.folder.join("bag.html"), "<p>first try</p>").unwrap();
    sent.say_and_end("1", "Stopping", ChatTurnState::Interrupted);
    sent.desk
        .workspace
        .take_over_design_copies(&sent.scratchpad);
    let by_hand = sent.person_saves("<p>by hand</p>");
    sent.says("2", "Let people pay later", &by_hand.current_version_id);
    sent.change_and_save("2");
    let saved = sent.desk.workspace.artifact(&sent.design.id, None).unwrap();

    let caller = AppCaller {
        chat_id: sent.desk.chat.clone(),
        turn_id: Some("2".into()),
        ..AppCaller::default()
    };
    let look = sent
        .desk
        .workspace
        .design_look(
            &sent.design.id,
            &[],
            None,
            false,
            &caller,
            &sent.scratchpad,
            &|| Ok(()),
        )
        .unwrap();
    assert_eq!(
        look.pages,
        Some(DesignLookPages::Version(saved.current_version_id))
    );
    let question = DesignCommand::Ask {
        design: sent.design.id.clone(),
        question: "Keep the address?".into(),
        screen: None,
        part: None,
        answers: Vec::new(),
        request_id: "ask".into(),
    };
    sent.command("2", question).unwrap();
    let again = sent.open("2");
    assert_eq!(
        fs::read_to_string(again.folder.join("bag.html")).unwrap(),
        "<p>bigger</p>"
    );
    // The older work is kept where it is.
    let kept = sent
        .desk
        .workspace
        .artifact_attempts(Some(&sent.design.id))
        .unwrap();
    assert!(kept.iter().any(|attempt| attempt.id == older), "{kept:?}");
}

#[test]
fn a_version_that_waits_for_the_person_takes_nothing_more_from_the_folder() {
    let mut sent = sent();
    let opened = sent.open("1");
    fs::write(opened.folder.join("bag.html"), "<p>seen</p>").unwrap();
    sent.person_saves("<p>by hand</p>");
    let DesignAnswer::Save(saved) = sent.save("1").unwrap() else {
        panic!("expected a save");
    };
    assert_eq!(saved.outcome, DesignOutcome::PersonDecides);
    let attempt = sent
        .desk
        .workspace
        .artifact_attempts(Some(&sent.design.id))
        .unwrap()
        .remove(0)
        .id;
    fs::write(opened.folder.join("bag.html"), "<p>never seen</p>").unwrap();

    // As at the end of a turn.
    sent.desk
        .workspace
        .take_over_design_copies(&sent.scratchpad);

    let (_, preview) = sent
        .desk
        .workspace
        .open_artifact_attempt_html_preview(&attempt)
        .unwrap();
    assert_eq!(
        preview
            .read(&sent.desk.workspace, "bag.html")
            .unwrap()
            .bytes,
        b"<p>seen</p>"
    );
    let note = sent.open("1").folder_note.unwrap();
    assert!(
        note.contains("bag.html") && note.contains("person's decision"),
        "{note}"
    );
    assert_eq!(
        fs::read_to_string(opened.folder.join("bag.html")).unwrap(),
        "<p>never seen</p>"
    );
    assert!(
        sent.desk
            .workspace
            .design_copies_hold_unsaved_work(&sent.scratchpad)
    );
}

#[test]
fn a_change_made_after_the_save_keeps_the_folder() {
    let mut sent = sent();
    sent.change_and_save("1");
    let unsaved = |sent: &Sent| {
        sent.desk
            .workspace
            .design_copies_hold_unsaved_work(&sent.scratchpad)
    };
    assert!(!unsaved(&sent));
    let folder = sent.open("1").folder;

    fs::write(folder.join("bag.html"), "<p>after the save</p>").unwrap();

    assert!(unsaved(&sent));
}

#[test]
fn a_change_in_the_view_of_an_imported_canvas_keeps_the_folder() {
    let mut sent = sent();
    let path = sent.desk.dir.path().join("board.zip");
    let mut zip = ZipWriter::new(fs::File::create(&path).unwrap());
    let canvas = r#"{"v":3,"pages":[{"id":"main","name":"Checkout"}],
        "boards":{"Home.dc.html":{"x":0,"y":0,"w":800,"h":600,"title":"Home","page":"main"}},
        "order":["Home.dc.html"]}"#;
    for (name, bytes) in [
        ("project/canvas.json", canvas),
        ("project/Home.dc.html", "<x-dc><p>Home</p></x-dc>"),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    let imported = sent
        .desk
        .workspace
        .save_artifact(
            "imported",
            NewArtifact {
                title: "Board".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members: vec![NewArtifactMember {
                    name: Some("board.zip".into()),
                    role: "canvas".into(),
                    source: ArtifactSource::Path(path),
                }],
                primary: None,
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap();
    // No message of the turn came from this Design, so the folder is only for reading.
    let command = DesignCommand::Open {
        design: imported.id,
        new: None,
    };
    let DesignAnswer::Open(opened) = sent.command("1", command).unwrap() else {
        panic!("expected the Design");
    };
    let unsaved = |sent: &Sent| {
        sent.desk
            .workspace
            .design_copies_hold_unsaved_work(&sent.scratchpad)
    };
    assert!(!unsaved(&sent));

    fs::write(opened.folder.join("Home.dc.html"), "<x-dc>mine</x-dc>").unwrap();

    assert!(unsaved(&sent));
}
