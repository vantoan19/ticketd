//! `design open`, `save`, `look` and `reply` through the real app channel, with the pretend
//! Harness behind the real Chat host and a test Workspace.
#![allow(clippy::panic, clippy::unwrap_used)] // Test setup and assertions.

use std::cell::Cell;
use std::fs;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use ticketd_chat_host::{ChatHost, EventKind, NativeItemId, NativeTurnId, SendMode, TurnOutcome};
use ticketd_core::app_channel::{self, AppCommand, AppReply, CallerClaims, SessionSecret};
use ticketd_core::{
    AgentChanges, AgentHarness, AgentRequestState, ArtifactAttempt, ArtifactAttemptState,
    ArtifactAttemptTarget, ArtifactRevision, ArtifactSource, ArtifactType, ChangeCheck,
    ChangeTarget, DesignAnswer, DesignChanges, DesignCommand, DesignFaultKind, DesignLooked,
    DesignOpened, DesignOutcome, DesignRequest, DesignSaved, DiscussionHistory, Error, FileLocator,
    NewAgentRequest, NewArtifact, NewArtifactAttempt, NewArtifactMember, NewChat, RunsWith,
    Workspace, WorkspaceGuard, WorkspaceSession,
};
use ticketd_test_support::chat::{FakeAdapter, Written};
use ticketd_test_support::workspace::temp_workspace;

use ticketd_webview_snapshot::{Looked, Missed};

use crate::app_channel::AppChannelServer;
use crate::design_look::{Camera, Limits, Looker};
use crate::extension_requests::ExtensionDialogs;

const BOTH: &str = r#"{"screens":[
    {"id":"bag","title":"Bag","size":{"width":390,"height":844},"file":"bag.html"},
    {"id":"pay","title":"Pay","size":{"width":390,"height":844},"file":"pay.html"}]}"#;
const BAG_ONLY: &str = r#"{"screens":[
    {"id":"bag","title":"Bag","size":{"width":390,"height":844},"file":"bag.html"}]}"#;

fn members(folder: &Path, bag: &str) -> Vec<NewArtifactMember> {
    fs::create_dir_all(folder).unwrap();
    [
        // Any role may hold the list; one saved from the command line need not be "design".
        ("ticketd-design.json", "list", BOTH),
        ("bag.html", "page", bag),
        ("pay.html", "page", "<link href=site.css><p>pay</p>"),
        ("site.css", "asset", "p { margin: 0 }"),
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
    .collect()
}

/// A Design with one comment, sent from it to a saved Agent whose turn is running.
struct Desk {
    directory: tempfile::TempDir,
    path: PathBuf,
    session: Arc<WorkspaceSession>,
    harness: FakeAdapter,
    host: ChatHost,
    _channel: AppChannelServer,
    chat: String,
    artifact: String,
    v1: String,
    discussion: String,
    /// The other comment of a Send with two.
    second: Option<String>,
}

/// What the person sends from the Design before a test starts.
enum Sends {
    /// The older request: one comment, to a saved Agent.
    Revision,
    /// Two comments in one Send, to the Chat's own harness.
    Comments,
}

impl Desk {
    async fn new() -> Self {
        Self::sending(Sends::Revision).await
    }

    async fn sending(sends: Sends) -> Self {
        Self::build(sends, Looker::new(None)).await
    }

    async fn with(looker: Looker) -> Self {
        Self::build(Sends::Revision, looker).await
    }

    async fn build(sends: Sends, looker: Looker) -> Self {
        let (directory, path) = temp_workspace().unwrap();
        let mut workspace = Workspace::open(&path).unwrap();
        workspace.act_as_local_person().unwrap();
        let artifact = workspace
            .save_artifact(
                "save",
                NewArtifact {
                    title: "Checkout".into(),
                    summary: None,
                    artifact_type: ArtifactType::Design,
                    members: members(
                        &directory.path().join("v1"),
                        "<link href=site.css><p>bag</p>",
                    ),
                    primary: Some("bag.html".into()),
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
                "bag.html",
                &FileLocator::Whole,
                "Make the total bigger",
                None,
            )
            .unwrap()
            .id;
        let chat = NewChat {
            title: None,
            harness: "codex".into(),
            execution_folder: directory.path().to_string_lossy().into_owned(),
            folder_managed: false,
            links: Vec::new(),
        };
        let mut second = None;
        let (chat_id, command, words) = match sends {
            Sends::Revision => {
                let agent = workspace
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
                let request = workspace
                    .request_change(
                        NewAgentRequest {
                            request_id: "revise".into(),
                            discussion_id: discussion.clone(),
                            agent_id: agent,
                            question: "Make the total bigger".into(),
                            excluded: Vec::new(),
                            chat,
                        },
                        &ChangeTarget::Artifact {
                            id: artifact.id.clone(),
                            version_id: artifact.version.id.clone(),
                        },
                    )
                    .unwrap();
                (
                    request.chat_id,
                    "revise",
                    "Make the total bigger".to_owned(),
                )
            }
            Sends::Comments => {
                let other = workspace
                    .start_artifact_discussion(
                        &artifact.id,
                        &artifact.version.id,
                        "pay.html",
                        &FileLocator::Whole,
                        "Say what it costs",
                        None,
                    )
                    .unwrap()
                    .id;
                second = Some(other.clone());
                let changes = DesignChanges {
                    artifact_id: artifact.id.clone(),
                    version_id: artifact.version.id.clone(),
                    discussion_ids: vec![discussion.clone(), other],
                    agent_id: None,
                    ..DesignChanges::default()
                };
                let chat_id = workspace.create_chat(Some("chat"), chat).unwrap().id;
                workspace
                    .prepare_design_changes("send", &chat_id, &changes)
                    .unwrap();
                let words = workspace.design_changes_message("send", &changes).unwrap();
                (chat_id, "send", words)
            }
        };
        drop(workspace);

        let session = WorkspaceSession::for_file(&path).unwrap();
        let harness = FakeAdapter::codex();
        let opener_session = session.clone();
        let opener = Arc::new(move || opener_session.workspace());
        let host = ChatHost::new(opener.clone(), vec![Arc::new(harness.clone())]).unwrap();
        host.set_addressing(Arc::new(|workspace, chat, message| {
            workspace
                .address_chat_input(chat, message)
                .map_err(|error| error.to_string())
        }));
        let callers = host.clone();
        let channel = AppChannelServer::start(
            &tokio::runtime::Handle::current(),
            &path,
            opener.clone(),
            ExtensionDialogs {
                sources: Arc::new(ticketd_core::source::ExtensionRegistry::new(
                    directory.path().join("extensions"),
                )),
                pending: Arc::default(),
                open_plugin: Arc::new(|_| Err("No plugin dialog.".into())),
                notify: Arc::new(|_| false),
            },
            Arc::new(move |proof, claims| callers.admit_caller(proof, claims)),
            vec![super::part(opener, looker)],
        )
        .unwrap();
        let desk = Self {
            directory,
            path,
            session,
            harness,
            host,
            _channel: channel,
            chat: chat_id,
            artifact: artifact.id,
            v1: artifact.version.id,
            discussion,
            second,
        };
        desk.send(command, &words).await;
        desk.running().await;
        desk
    }

    fn workspace(&self) -> WorkspaceGuard {
        self.session.workspace().unwrap()
    }

    async fn send(&self, command_id: &str, text: &str) {
        self.host
            .send_identified(
                &self.chat,
                command_id,
                text,
                SendMode::Auto,
                Vec::new(),
                Vec::new(),
            )
            .await
            .unwrap();
    }

    /// The proof of the session that runs now.
    fn proof(&self) -> SessionSecret {
        self.harness.opens().last().unwrap().secret.unwrap()
    }

    /// Wait until the session knows the running turn.
    async fn running(&self) {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let turn = self.workspace().chat(&self.chat).unwrap().active_turn;
                if let (Some(turn), Some(open)) = (turn, self.harness.opens().last())
                    && let Ok(caller) = self
                        .host
                        .admit_caller(open.secret, &CallerClaims::default())
                    && caller.caller().turn_id == Some(turn.id)
                {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
    }

    async fn end_turn(&self, native: &str) {
        assert!(
            self.harness
                .emit(EventKind::TurnEnded {
                    turn: NativeTurnId::new(native),
                    outcome: TurnOutcome::Completed,
                    submissions: Vec::new(),
                })
                .await
        );
        tokio::time::timeout(Duration::from_secs(5), async {
            while self
                .workspace()
                .chat(&self.chat)
                .unwrap()
                .active_turn
                .is_some()
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
    }

    async fn call(
        &self,
        proof: SessionSecret,
        claims: CallerClaims,
        command: DesignCommand,
    ) -> AppReply {
        let path = self.path.clone();
        let command = AppCommand::new("design", command.words().unwrap());
        tokio::task::spawn_blocking(move || {
            app_channel::call(&path, claims, proof, command)
                .unwrap()
                .reply
        })
        .await
        .unwrap()
    }

    async fn answer(&self, command: DesignCommand) -> Result<DesignAnswer, String> {
        match self
            .call(self.proof(), CallerClaims::default(), command)
            .await
        {
            AppReply::Success { output } => Ok(serde_json::from_value(output).unwrap()),
            AppReply::Error { message, .. } => Err(message),
            AppReply::Waiting { .. } => panic!("still waiting"),
        }
    }

    async fn open(&self) -> DesignOpened {
        let design = format!("ticketd://artifact/{}", self.artifact);
        match self.answer(DesignCommand::Open { design, new: None }).await {
            Ok(DesignAnswer::Open(opened)) => *opened,
            other => panic!("expected the Design, got {other:?}"),
        }
    }

    fn save_command(&self, request_id: &str, note: Option<&str>) -> DesignCommand {
        DesignCommand::Save {
            design: self.artifact.clone(),
            note: note.map(str::to_owned),
            request_id: request_id.into(),
        }
    }

    async fn save(&self, request_id: &str) -> Result<DesignSaved, String> {
        match self.answer(self.save_command(request_id, None)).await? {
            DesignAnswer::Save(saved) => Ok(saved),
            other => panic!("expected a save, got {other:?}"),
        }
    }

    async fn reply(&self, request_id: &str, comment: &str, text: &str) -> Result<(), String> {
        let command = DesignCommand::Reply {
            design: self.artifact.clone(),
            comment: comment.to_owned(),
            text: text.to_owned(),
            request_id: request_id.into(),
        };
        match self.answer(command).await? {
            DesignAnswer::Reply(_) => Ok(()),
            other => panic!("expected a reply, got {other:?}"),
        }
    }

    /// The harness's last words, then the end of its turn.
    async fn say_and_end(&self, native: &str, words: &str) {
        assert!(
            self.harness
                .emit(EventKind::MessageCompleted {
                    turn: NativeTurnId::new(native),
                    item: NativeItemId::new("last"),
                    text: words.to_owned(),
                })
                .await
        );
        self.end_turn(native).await;
    }

    /// The one Send of the Design, once the Workspace says it ended.
    async fn answered(&self) -> DesignRequest {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let mut requests = self
                    .workspace()
                    .design_requests(&self.artifact)
                    .unwrap()
                    .requests;
                assert_eq!(requests.len(), 1);
                let request = requests.remove(0);
                if request.state == AgentRequestState::Answered {
                    return request;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap()
    }

    /// What was written into a comment after its first words.
    fn said(&self, comment: &str) -> Vec<String> {
        self.workspace()
            .discussion(comment, 10, 0)
            .unwrap()
            .entries
            .into_iter()
            .skip(1)
            .map(|entry| entry.body)
            .collect()
    }

    /// The version each comment was told it led to.
    fn result_at(&self, comment: &str) -> Vec<Option<String>> {
        self.workspace()
            .discussion(comment, 1, 0)
            .unwrap()
            .discussion
            .outcomes
            .into_iter()
            .map(|outcome| outcome.revision)
            .collect()
    }

    /// The person saves a version while the Agent works.
    fn revise_myself(&self) -> String {
        self.workspace()
            .revise_artifact(
                "mine",
                &self.artifact,
                ArtifactRevision {
                    expected_version_id: self.v1.clone(),
                    members: members(&self.directory.path().join("mine"), "<p>mine</p>"),
                    primary: Some("bag.html".into()),
                    agent: None,
                    note: None,
                },
            )
            .unwrap()
            .artifact
            .version
            .id
    }

    /// The unfinished versions of the Design.
    fn unfinished(&self) -> Vec<ArtifactAttempt> {
        self.workspace()
            .artifact_attempts(Some(&self.artifact))
            .unwrap()
    }

    /// The end of a turn saves the folder off the event's own path.
    async fn unfinished_until(&self, what: impl Fn(&[ArtifactAttempt]) -> bool) {
        tokio::time::timeout(Duration::from_secs(5), async {
            while !what(&self.unfinished()) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
    }

    fn versions(&self) -> usize {
        self.workspace()
            .artifact_history(&self.artifact)
            .unwrap()
            .len()
    }

    fn check(&self) -> ChangeCheck {
        self.workspace().change_requests(&self.discussion).unwrap()[0]
            .check
            .clone()
    }

    fn member_names(&self) -> Vec<String> {
        let current = self.workspace().artifact(&self.artifact, None).unwrap();
        let mut names: Vec<String> = current
            .version
            .members
            .into_iter()
            .map(|member| member.name)
            .collect();
        names.sort();
        names
    }
}

fn number(saved: &DesignSaved) -> Option<u32> {
    saved.version.as_ref().map(|version| version.number)
}

#[tokio::test]
async fn the_asked_agent_saves_one_linked_result() {
    let desk = Desk::new().await;

    let opened = desk.open().await;
    assert!(opened.may_save, "{:?}", opened.why_not);
    // `design reply` would refuse this request, so the answer says how it is answered.
    let note = opened.answer_note.as_deref().unwrap_or_default();
    assert!(note.contains("takes no `design reply`"), "{note}");
    assert_eq!(opened.starts_from.unwrap().version_id, desk.v1);
    assert_eq!(opened.current, None);
    assert_eq!(
        opened
            .screens
            .iter()
            .map(|screen| screen.file.as_str())
            .collect::<Vec<_>>(),
        ["bag.html", "pay.html"]
    );
    assert_eq!(opened.asked.len(), 1);
    assert_eq!(opened.asked[0].id, desk.discussion);
    assert_eq!(opened.asked[0].words, "Make the total bigger");
    assert_eq!(opened.asked[0].screen.as_deref(), Some("bag"));

    // A copied Chat ID is no proof.
    let copied = CallerClaims {
        chat_id: Some("another-chat".into()),
        ..CallerClaims::default()
    };
    assert!(matches!(
        desk.call(desk.proof(), copied, desk.save_command("s0", None))
            .await,
        AppReply::Error { code, .. } if code == "caller_mismatch"
    ));
    assert!(matches!(
        desk.call(SessionSecret::generate(), CallerClaims::default(), desk.save_command("s0", None))
            .await,
        AppReply::Error { code, .. } if code == "inactive_session"
    ));

    fs::write(opened.folder.join("bag.html"), "<p>bigger total</p>").unwrap();
    let saved = desk.save("s1").await.unwrap();
    assert_eq!(saved.outcome, DesignOutcome::Saved);
    assert_eq!(number(&saved), Some(2));
    assert_eq!(
        desk.check(),
        ChangeCheck::ArtifactSaved {
            artifact_id: desk.artifact.clone(),
            version_id: saved.version.clone().unwrap().version_id,
            number: 2,
        }
    );
    let credited = desk.workspace().chat_artifacts(&desk.chat).unwrap();
    assert_eq!(credited.len(), 1);
    assert!(credited[0].turn_id.is_some());

    assert_eq!(desk.save("s1").await.unwrap(), saved);
    let other = desk
        .answer(desk.save_command("s1", Some("Other input")))
        .await;
    assert!(other.is_err(), "{other:?}");
    fs::write(opened.folder.join("bag.html"), "<p>again</p>").unwrap();
    let again = desk.save("s2").await.unwrap();
    assert_eq!(again.outcome, DesignOutcome::AlreadySaved);
    assert_eq!(again.version, saved.version);
    assert_eq!(desk.versions(), 2);
    let reopened = desk.open().await;
    assert!(!reopened.may_save);
    assert_eq!(reopened.result, saved.version);
}

#[tokio::test]
async fn saving_without_a_change_adds_no_version() {
    let desk = Desk::new().await;
    desk.open().await;

    let saved = desk.save("s1").await.unwrap();

    assert_eq!(saved.outcome, DesignOutcome::Unchanged);
    assert_eq!(desk.versions(), 1);
}

#[tokio::test]
async fn a_screen_that_leaves_the_list_takes_its_page_along() {
    let desk = Desk::new().await;
    let opened = desk.open().await;

    fs::write(opened.folder.join("ticketd-design.json"), BAG_ONLY).unwrap();
    let saved = desk.save("s1").await.unwrap();

    assert_eq!(saved.outcome, DesignOutcome::Saved);
    assert_eq!(
        desk.member_names(),
        ["bag.html", "site.css", "ticketd-design.json"]
    );
    let reopened = desk.open().await;
    assert!(!reopened.folder.join("pay.html").exists());
    assert_eq!(reopened.screens.len(), 1);
}

#[tokio::test]
async fn a_message_meanwhile_keeps_the_permission_and_a_later_turn_has_none() {
    let desk = Desk::new().await;
    let opened = desk.open().await;

    // The rule looks at the running turn, not at the last thing the person wrote. This
    // message would carry other context than the request, so it waits for its own turn.
    desk.send("follow-up", "And the button").await;
    assert!(desk.open().await.may_save);
    let queued = desk.workspace().chat_queue(&desk.chat).unwrap();
    assert_eq!(queued.len(), 1);
    desk.workspace()
        .withdraw_chat_input(&desk.chat, &queued[0].id)
        .unwrap();

    desk.end_turn("turn-1").await;
    // A turn that changed nothing leaves no unfinished version behind.
    desk.unfinished_until(<[ArtifactAttempt]>::is_empty).await;
    let ended = desk.save("s1").await.unwrap_err();
    assert!(ended.contains("turn has ended"), "{ended}");

    desk.send("next", "Now something else").await;
    desk.running().await;
    let later = desk.open().await;
    assert!(!later.may_save);
    let why = later.why_not.unwrap();
    assert!(why.contains("no message of this turn"), "{why}");
    assert!(why.contains("in your folder"), "{why}");
    // Looking starts nothing, and leaves what the Agent changed alone.
    assert_eq!(later.attempt_id, None);
    fs::write(opened.folder.join("bag.html"), "<p>kept</p>").unwrap();
    let note = desk.open().await.folder_note.unwrap();
    assert!(note.contains("bag.html"), "{note}");
    assert_eq!(
        fs::read_to_string(opened.folder.join("bag.html")).unwrap(),
        "<p>kept</p>"
    );
    assert!(desk.unfinished().is_empty());
    let refused = desk.save("s2").await.unwrap_err();
    assert!(refused.contains("no message of this turn"), "{refused}");
    assert_eq!(desk.versions(), 1);
}

#[tokio::test]
async fn looking_does_not_wake_stopped_work() {
    let desk = Desk::new().await;
    let opened = desk.open().await;
    fs::write(opened.folder.join("bag.html"), "<p>half</p>").unwrap();
    let attempt = opened.attempt_id.unwrap();
    desk.end_turn("turn-1").await;
    desk.unfinished_until(|work| work.first().is_some_and(|work| work.done > 0))
        .await;
    desk.workspace().stop_artifact_attempt(&attempt).unwrap();
    desk.send("next", "What do you think of it?").await;
    desk.running().await;

    let looked = desk.open().await;

    assert_eq!(looked.attempt_id.as_deref(), Some(attempt.as_str()));
    assert_eq!(desk.unfinished()[0].state, ArtifactAttemptState::Unfinished);
}

#[tokio::test]
async fn a_stop_of_the_unfinished_version_alone_holds_for_the_turn_that_writes_it() {
    let desk = Desk::new().await;
    let opened = desk.open().await;
    fs::write(opened.folder.join("bag.html"), "<p>half</p>").unwrap();

    desk.workspace()
        .stop_artifact_attempt(&opened.attempt_id.unwrap())
        .unwrap();

    assert!(desk.save("s1").await.is_err());
    assert!(!desk.open().await.may_save);
    assert!(desk.save("s2").await.is_err());
    assert_eq!(desk.versions(), 1);
}

#[tokio::test]
async fn continue_after_the_persons_stop_goes_on_with_the_request_and_may_save() {
    let desk = Desk::sending(Sends::Comments).await;
    let opened = desk.open().await;
    fs::write(opened.folder.join("bag.html"), "<p>half</p>").unwrap();
    let turn = desk
        .workspace()
        .chat(&desk.chat)
        .unwrap()
        .active_turn
        .unwrap()
        .id;

    desk.host.stop(&desk.chat).await.unwrap();
    desk.end_turn("turn-1").await;
    desk.host
        .continue_interrupted(&desk.chat, &turn)
        .await
        .unwrap();
    desk.running().await;

    let again = desk.open().await;
    assert!(again.may_save, "{:?}", again.why_not);
    fs::write(again.folder.join("bag.html"), "<p>whole</p>").unwrap();
    assert_eq!(desk.save("s1").await.unwrap().outcome, DesignOutcome::Saved);
}

#[tokio::test]
async fn stop_and_trash_end_the_permission() {
    let desk = Desk::new().await;
    desk.open().await;
    let old = desk.proof();

    desk.host.stop(&desk.chat).await.unwrap();
    assert!(matches!(
        desk.call(old, CallerClaims::default(), desk.save_command("s1", None))
            .await,
        AppReply::Error { .. }
    ));
    // A turn ends only when the harness says so.
    desk.end_turn("turn-1").await;

    desk.send("after-stop", "Go on").await;
    desk.running().await;
    assert!(matches!(
        desk.call(old, CallerClaims::default(), desk.save_command("s2", None))
            .await,
        AppReply::Error { .. }
    ));

    let latest = desk.proof();
    desk.host.trash(&desk.chat).await.unwrap();
    assert!(matches!(
        desk.call(
            latest,
            CallerClaims::default(),
            desk.save_command("s3", None)
        )
        .await,
        AppReply::Error { .. }
    ));
    assert_eq!(desk.versions(), 1);
}

#[tokio::test]
async fn a_newer_current_version_keeps_both_and_the_person_chooses() {
    let desk = Desk::new().await;
    let opened = desk.open().await;
    let current = desk.revise_myself();
    fs::write(opened.folder.join("bag.html"), "<p>theirs</p>").unwrap();

    let kept = desk.save("s1").await.unwrap();

    assert_eq!(kept.outcome, DesignOutcome::PersonDecides);
    assert_eq!(desk.save("s1").await.unwrap(), kept);
    assert_eq!(desk.versions(), 2);
    let ChangeCheck::ArtifactWaiting { attempt_id, .. } = desk.check() else {
        panic!("expected a waiting request, got {:?}", desk.check());
    };
    // The choice is the person's: no session is told to go on, and none can.
    let mut agent = Workspace::open(&desk.path).unwrap();
    assert_eq!(agent.design_copy_reminder(&desk.chat).unwrap(), None);
    agent.act_for_chat(&desk.chat).unwrap();
    let refused = agent.continue_artifact_attempt(&attempt_id).unwrap_err();
    assert!(
        refused.to_string().contains("waits for the person"),
        "{refused}"
    );
    // The dialogs for a save that failed open on it, and their choice is the result.
    let chosen = desk
        .workspace()
        .save_failed_artifact_attempt_as(
            "apply",
            &attempt_id,
            ticketd_core::ArtifactAttemptFinish {
                expected_version_id: Some(current),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        desk.check(),
        ChangeCheck::ArtifactSaved {
            artifact_id: desk.artifact.clone(),
            version_id: chosen.artifact.version.id,
            number: chosen.artifact.version.number,
        }
    );
    assert_eq!(desk.versions(), 3);
}

#[tokio::test]
async fn a_folder_of_another_unfinished_version_is_not_read_as_this_one() {
    let (camera, _) = pretend("{}", || {});
    let desk = Desk::with(Looker::new(Some(camera))).await;
    let opened = desk.open().await;
    fs::write(opened.folder.join("bag.html"), "<p>new bag</p>").unwrap();
    let mut agent = Workspace::open(&desk.path).unwrap();
    agent.act_for_chat(&desk.chat).unwrap();
    agent
        .start_artifact_attempt(
            "newer",
            NewArtifactAttempt {
                target: ArtifactAttemptTarget::Artifact {
                    artifact_id: desk.artifact.clone(),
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

    let saved = desk.save("s1").await.unwrap_err();
    let looked = desk
        .answer(DesignCommand::Look {
            design: desk.artifact.clone(),
            screens: Vec::new(),
            version: None,
            dark: false,
        })
        .await
        .unwrap_err();

    for refused in [saved, looked] {
        assert!(refused.contains("another unfinished version"), "{refused}");
        assert!(refused.contains("ticketd design open"), "{refused}");
    }
    assert_eq!(desk.versions(), 1);
    // `open` switches the folder on purpose and keeps what was changed with the first.
    desk.open().await;
    assert_eq!(desk.unfinished().iter().map(|a| a.done).sum::<u32>(), 1);
}

#[tokio::test]
async fn an_adviser_and_a_run_look_and_a_late_stop_saves_nothing() {
    let desk = Desk::new().await;
    let opened = desk.open().await;
    let caller = desk
        .host
        .admit_caller(Some(desk.proof()), &CallerClaims::default())
        .unwrap()
        .caller();
    let elsewhere = desk.directory.path().join("adviser");
    fs::create_dir_all(&elsewhere).unwrap();
    let allowed = || Ok(());

    let mut adviser = caller.clone();
    adviser.advice_lead_chat_id = Some("lead".into());
    let mut run = caller.clone();
    run.run_id = Some("run".into());
    for onlooker in [adviser, run] {
        let open = DesignCommand::Open {
            new: None,
            design: desk.artifact.clone(),
        };
        let Ok(DesignAnswer::Open(looked)) = desk
            .workspace()
            .design_command(open, &onlooker, &elsewhere, &allowed)
        else {
            panic!("an onlooker may open");
        };
        assert!(!looked.may_save);
        assert_eq!(looked.attempt_id, None);
        assert!(looked.folder.join("bag.html").exists());
        let refused = desk.workspace().design_command(
            desk.save_command("s0", None),
            &onlooker,
            &elsewhere,
            &allowed,
        );
        assert!(refused.is_err(), "{refused:?}");
    }

    // Stop arrives between the early check and the write.
    fs::write(opened.folder.join("bag.html"), "<p>late</p>").unwrap();
    let scratchpad = desk.harness.opens()[0].scratchpad.clone().unwrap();
    let checks = Cell::new(0);
    let stopped_in_between = || {
        checks.set(checks.get() + 1);
        match checks.get() {
            1 => Ok(()),
            _ => Err(Error::Artifact("stopped".into())),
        }
    };
    let refused = desk.workspace().design_command(
        desk.save_command("s1", None),
        &caller,
        &scratchpad,
        &stopped_in_between,
    );
    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(checks.get(), 2);
    assert_eq!(desk.versions(), 1);
    assert_eq!(desk.check(), ChangeCheck::Unchanged);
    // The work is still there to save.
    assert_eq!(desk.save("s1").await.unwrap().outcome, DesignOutcome::Saved);
}

#[tokio::test]
async fn one_send_carries_several_comments_to_one_version_with_a_reply_each() {
    let desk = Desk::sending(Sends::Comments).await;
    let second = desk.second.clone().unwrap();

    let submitted = desk
        .harness
        .written()
        .into_iter()
        .find_map(|written| match written {
            Written::Submit(submission) => Some(submission),
            _ => None,
        })
        .unwrap();
    let told = format!("{}\n{}", submitted.context.join("\n"), submitted.text);
    assert!(
        told.contains(&format!("Comment {}", desk.discussion)),
        "{told}"
    );
    assert!(told.contains(&format!("Comment {second}")), "{told}");
    assert!(told.contains("ticketd design reply"), "{told}");

    let opened = desk.open().await;
    assert!(opened.may_save, "{:?}", opened.why_not);
    assert_eq!(
        opened
            .asked
            .iter()
            .map(|asked| asked.words.as_str())
            .collect::<Vec<_>>(),
        ["Make the total bigger", "Say what it costs"]
    );
    fs::write(opened.folder.join("bag.html"), "<p>bigger total</p>").unwrap();
    // The same turn looks at what it made before it saves.
    assert_eq!(desk.look(&[], false).await.screens.len(), 0);
    let saved = desk.save("s1").await.unwrap();

    assert_eq!(number(&saved), Some(2));
    assert_eq!(saved.unreplied, [desk.discussion.clone(), second.clone()]);
    assert_eq!(desk.versions(), 2);
    let version = saved.version.clone().unwrap().version_id;
    assert_eq!(desk.result_at(&desk.discussion), [Some(version.clone())]);
    assert_eq!(desk.result_at(&second), [Some(version.clone())]);
    // The reply of ticketd was lost: the same command reads the same result.
    assert_eq!(desk.save("s1").await.unwrap(), saved);

    desk.reply("r1", &desk.discussion, "The total is bigger")
        .await
        .unwrap();
    // The thread is this computer's, though no saved Agent was asked in it.
    assert_eq!(
        desk.workspace()
            .discussion_history(&desk.discussion)
            .unwrap(),
        DiscussionHistory::Here
    );
    desk.reply("r1", &desk.discussion, "The total is bigger")
        .await
        .unwrap();
    desk.reply("r2", &desk.discussion, "The total is bigger")
        .await
        .unwrap();
    let another = desk.reply("r3", &desk.discussion, "And blue").await;
    assert!(another.is_err(), "{another:?}");
    let unknown = desk.reply("r4", "no-such-comment", "Done").await;
    assert!(unknown.is_err(), "{unknown:?}");

    desk.say_and_end("turn-1", "I made the total bigger.").await;
    let request = desk.answered().await;
    desk.workspace().publish_agent_answers().unwrap();
    desk.workspace().publish_agent_answers().unwrap();

    assert_eq!(desk.said(&desk.discussion), ["The total is bigger"]);
    assert_eq!(desk.said(&second), ["I made the total bigger."]);
    assert_eq!(request.result.unwrap().version_id, Some(version));
    let request = desk.answered().await;
    assert_eq!(
        request
            .comments
            .iter()
            .map(|comment| comment.general)
            .collect::<Vec<_>>(),
        [false, true]
    );
    let late = desk.reply("r5", &second, "Added the price").await;
    assert!(late.is_err(), "{late:?}");
}

#[tokio::test]
async fn a_follow_up_sent_meanwhile_joins_the_turn_and_it_keeps_the_right_to_save() {
    let desk = Desk::sending(Sends::Comments).await;
    let opened = desk.open().await;

    desk.send("follow-up", "And keep the colours").await;

    // Unlike the older request, an ordinary message: nothing holds the follow-up back.
    tokio::time::timeout(Duration::from_secs(5), async {
        while !desk.workspace().chat_queue(&desk.chat).unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert!(desk.open().await.may_save);
    fs::write(opened.folder.join("bag.html"), "<p>bigger</p>").unwrap();
    assert_eq!(desk.save("s1").await.unwrap().outcome, DesignOutcome::Saved);
}

#[tokio::test]
async fn a_message_that_only_follows_gets_no_right() {
    let desk = Desk::sending(Sends::Comments).await;
    desk.say_and_end("turn-1", "Which total do you mean?").await;
    desk.answered().await;
    desk.workspace().publish_agent_answers().unwrap();
    // Asking back answers the comments; they stay open to be sent again.
    assert_eq!(desk.said(&desk.discussion), ["Which total do you mean?"]);

    desk.send("next", "The last one").await;
    desk.running().await;

    let refused = desk.save("s1").await.unwrap_err();
    assert!(refused.contains("no message of this turn"), "{refused}");
    assert_eq!(desk.versions(), 1);
}

#[tokio::test]
async fn a_comment_on_its_way_is_not_sent_twice_and_a_send_taken_back_is_gone() {
    let desk = Desk::sending(Sends::Comments).await;
    let changes = DesignChanges {
        artifact_id: desk.artifact.clone(),
        version_id: desk.v1.clone(),
        discussion_ids: vec![desk.discussion.clone()],
        agent_id: None,
        ..DesignChanges::default()
    };

    let twice = desk
        .workspace()
        .prepare_design_changes("again", &desk.chat, &changes);
    assert!(twice.is_err(), "{twice:?}");

    desk.say_and_end("turn-1", "Which one?").await;
    desk.answered().await;
    desk.send("busy", "Something else").await;
    desk.running().await;
    desk.workspace()
        .prepare_design_changes("again", &desk.chat, &changes)
        .unwrap();
    // It waits for its own turn, and can be taken back while it waits.
    desk.host
        .send_identified(
            &desk.chat,
            "again",
            "Make the total bigger",
            SendMode::Queue,
            Vec::new(),
            Vec::new(),
        )
        .await
        .unwrap();
    let states = || {
        desk.workspace()
            .design_requests(&desk.artifact)
            .unwrap()
            .requests
            .into_iter()
            .map(|request| request.state)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        states(),
        [AgentRequestState::Answered, AgentRequestState::Waiting]
    );
    let queued = desk.workspace().chat_queue(&desk.chat).unwrap();
    desk.workspace()
        .withdraw_chat_input(&desk.chat, &queued[0].id)
        .unwrap();
    assert_eq!(states(), [AgentRequestState::Answered]);
}

#[tokio::test]
async fn a_request_made_during_the_work_waits_in_the_queue() {
    let desk = Desk::sending(Sends::Comments).await;
    desk.running().await;

    let later = desk
        .host
        .send_identified(
            &desk.chat,
            "later",
            "Let people pay later",
            SendMode::AfterTurn,
            Vec::new(),
            Vec::new(),
        )
        .await
        .unwrap();

    let queue = desk.workspace().chat_queue(&desk.chat).unwrap();
    assert!(queue.iter().any(|input| input.id == later.id));
}

#[tokio::test]
async fn a_send_into_a_saved_agents_chat_is_that_agents_to_save() {
    let desk = Desk::new().await;
    desk.say_and_end("turn-1", "I would rather not.").await;
    let changes = DesignChanges {
        artifact_id: desk.artifact.clone(),
        version_id: desk.v1.clone(),
        discussion_ids: vec![desk.discussion.clone()],
        agent_id: None,
        ..DesignChanges::default()
    };
    desk.workspace()
        .prepare_design_changes("send", &desk.chat, &changes)
        .unwrap();
    desk.send("send", "Make the total bigger").await;
    desk.running().await;

    let opened = desk.open().await;
    assert!(opened.may_save, "{:?}", opened.why_not);
}

#[tokio::test]
async fn a_send_that_meets_a_newer_version_waits_for_the_person() {
    let desk = Desk::sending(Sends::Comments).await;
    let opened = desk.open().await;
    let current = desk.revise_myself();
    fs::write(opened.folder.join("bag.html"), "<p>theirs</p>").unwrap();

    let kept = desk.save("s1").await.unwrap();

    assert_eq!(kept.outcome, DesignOutcome::PersonDecides);
    assert_eq!(desk.versions(), 2);
    let waiting = desk
        .workspace()
        .design_requests(&desk.artifact)
        .unwrap()
        .requests[0]
        .waiting_version;
    assert!(waiting.is_some());
    let attempt = desk.unfinished()[0].id.clone();
    let chosen = desk
        .workspace()
        .save_failed_artifact_attempt_as(
            "apply",
            &attempt,
            ticketd_core::ArtifactAttemptFinish {
                expected_version_id: Some(current),
                ..Default::default()
            },
        )
        .unwrap();
    let version = Some(chosen.artifact.version.id);
    assert_eq!(
        desk.result_at(&desk.discussion),
        std::slice::from_ref(&version)
    );
    assert_eq!(desk.result_at(desk.second.as_ref().unwrap()), [version]);
}

#[tokio::test]
async fn continue_after_a_lost_process_lets_the_send_be_saved() {
    let desk = Desk::sending(Sends::Comments).await;
    let opened = desk.open().await;
    let turn = desk
        .workspace()
        .chat(&desk.chat)
        .unwrap()
        .active_turn
        .unwrap();
    desk.harness.lose_process().await;
    tokio::time::timeout(Duration::from_secs(5), async {
        while desk
            .workspace()
            .chat(&desk.chat)
            .unwrap()
            .active_turn
            .is_some()
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();

    desk.host
        .continue_interrupted(&desk.chat, &turn.id)
        .await
        .unwrap();
    desk.running().await;

    fs::write(opened.folder.join("bag.html"), "<p>after all</p>").unwrap();
    assert!(desk.open().await.may_save);
    assert_eq!(desk.save("s1").await.unwrap().outcome, DesignOutcome::Saved);
}

/// Every page the window was sent to, as the preview server answered it.
type Fetched = Arc<Mutex<Vec<String>>>;

fn fetch(url: &tauri::Url) -> String {
    let address = format!("127.0.0.1:{}", url.port().unwrap());
    let mut stream = std::net::TcpStream::connect(&address).unwrap();
    write!(
        stream,
        "GET {} HTTP/1.1\r\nHost: {address}\r\nSec-Fetch-Dest: document\r\n\
         Sec-Fetch-Mode: navigate\r\n\r\n",
        url.path()
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer
}

/// The Design of each drawing, and whether the preview had given the page before and
/// after it was fetched.
type Served = Arc<Mutex<Vec<(String, bool, bool)>>>;

/// A window that draws every page as the picture `PICTURE` with `report`, after `first`
/// ran once.
fn pretend(report: &'static str, first: impl Fn() + Send + Sync + 'static) -> (Camera, Fetched) {
    let (camera, fetched, _) = pretend_asking(report, first);
    (camera, fetched)
}

/// The same, noting what the window is told about each page.
fn pretend_asking(
    report: &'static str,
    first: impl Fn() + Send + Sync + 'static,
) -> (Camera, Fetched, Served) {
    let fetched = Fetched::default();
    let served = Served::default();
    let (pages, asked) = (Arc::clone(&fetched), Arc::clone(&served));
    let first = Arc::new(first);
    let camera: Camera = Arc::new(move |drawing| {
        let (pages, asked, first) = (Arc::clone(&pages), Arc::clone(&asked), Arc::clone(&first));
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                let before = (drawing.served)();
                pages.lock().unwrap().push(fetch(&drawing.shot.url));
                asked
                    .lock()
                    .unwrap()
                    .push((drawing.design, before, (drawing.served)()));
                first();
            })
            .await
            .unwrap();
            Ok(Looked {
                png: b"PICTURE".to_vec(),
                report: report.to_owned(),
                one_color: false,
            })
        })
    });
    (camera, fetched, served)
}

impl Desk {
    async fn look(&self, screens: &[&str], dark: bool) -> DesignLooked {
        let command = DesignCommand::Look {
            design: self.artifact.clone(),
            screens: screens.iter().map(|screen| (*screen).to_owned()).collect(),
            version: None,
            dark,
        };
        match self.answer(command).await {
            Ok(DesignAnswer::Look(looked)) => looked,
            other => panic!("expected a look, got {other:?}"),
        }
    }
}

fn ids(looked: &DesignLooked) -> Vec<&str> {
    looked.screens.iter().map(|one| one.id.as_str()).collect()
}

#[tokio::test]
async fn a_look_draws_what_changed_into_the_scratchpad_and_hands_it_over() {
    let (camera, pages, served) = pretend_asking(r#"{"errors":["total is not defined"]}"#, || {});
    let desk = Desk::with(Looker::new(Some(camera))).await;
    let opened = desk.open().await;
    fs::write(
        opened.folder.join("bag.html"),
        "<p>new bag</p><img src=print.png>",
    )
    .unwrap();

    let looked = desk.look(&[], true).await;

    assert_eq!(ids(&looked), ["bag"]);
    assert_eq!(looked.next, Vec::<String>::new());
    assert_eq!(looked.note, None);
    let picture = looked.screens[0].picture.clone().unwrap();
    assert!(picture.ends_with("bag-dark.png"), "{picture:?}");
    assert!(!picture.starts_with(&opened.folder));
    assert_eq!(picture.parent().unwrap().parent(), opened.folder.parent());
    assert_eq!(fs::read(&picture).unwrap(), b"PICTURE");
    assert_eq!(looked.screens[0].faults[0].kind, DesignFaultKind::PageError);
    assert!(pages.lock().unwrap()[0].contains("<p>new bag</p>"));
    // The window is told whose page it draws, and whether the preview gave it.
    assert_eq!(
        served.lock().unwrap()[0],
        (desk.artifact.clone(), false, true)
    );
    // Looking hands the screen over, and makes no version.
    assert_eq!(desk.unfinished()[0].done, 1);
    assert_eq!(desk.versions(), 1);

    // A screen nobody changed is drawn from the version the work started from.
    let looked = desk.look(&["pay"], false).await;
    assert_eq!(ids(&looked), ["pay"]);
    assert!(pages.lock().unwrap()[1].contains("<p>pay</p>"));
}

#[tokio::test]
async fn many_screens_come_in_parts() {
    let (camera, _) = pretend("{}", || {});
    let mut looker = Looker::new(Some(camera));
    looker.limits = Limits {
        answer_bytes: 0,
        ..Limits::default()
    };
    let desk = Desk::with(looker).await;

    let looked = desk.look(&[], false).await;

    assert_eq!(ids(&looked), ["bag"]);
    assert_eq!(looked.next, ["pay"]);
    // Nothing was opened, so there is no folder that could differ.
    assert_eq!(looked.note, None);
}

#[tokio::test]
async fn a_file_removed_while_it_is_drawn_leaves_no_picture() {
    let removed: Arc<OnceLock<PathBuf>> = Arc::default();
    let workspace = Arc::clone(&removed);
    let (camera, _) = pretend("{}", move || {
        rusqlite::Connection::open(workspace.get().unwrap())
            .unwrap()
            .execute(
                "UPDATE attachments SET quarantined = 1 WHERE original_filename = 'site.css'",
                [],
            )
            .unwrap();
    });
    let desk = Desk::with(Looker::new(Some(camera))).await;
    removed.set(desk.path.clone()).unwrap();
    let opened = desk.open().await;

    let looked = desk.look(&["pay"], false).await;

    assert!(looked.screens.is_empty());
    assert!(looked.note.unwrap().contains("removed"));
    let pictures = opened.folder.with_file_name(format!(
        "{}.pictures",
        opened.folder.file_name().unwrap().to_str().unwrap()
    ));
    assert_eq!(fs::read_dir(pictures).unwrap().count(), 0);
}

#[tokio::test]
async fn a_computer_without_pictures_still_checks_the_list_and_does_not_fail() {
    let desk = Desk::new().await;
    let opened = desk.open().await;
    fs::write(
        opened.folder.join("ticketd-design.json"),
        BOTH.replace("pay.html", "gone.html"),
    )
    .unwrap();

    let looked = desk.look(&[], false).await;

    assert!(looked.screens.is_empty());
    assert!(
        looked
            .note
            .unwrap()
            .starts_with("Pictures are not available here")
    );
    assert!(
        looked.list.iter().any(|line| line.contains("gone.html")),
        "{:?}",
        looked.list
    );
}

#[tokio::test]
async fn a_window_that_draws_nothing_is_said_once_and_is_no_failure() {
    let camera: Camera = Arc::new(|_| Box::pin(async { Err(Missed::NotDrawn("drawing")) }));
    let desk = Desk::with(Looker::new(Some(camera))).await;

    let looked = desk.look(&[], false).await;

    assert!(looked.screens.is_empty());
    assert!(
        looked
            .note
            .unwrap()
            .starts_with("Pictures are not available here")
    );

    // A page that never finishes is that page's own trouble.
    let camera: Camera = Arc::new(|_| Box::pin(async { Err(Missed::NotDrawn("loading")) }));
    let desk = Desk::with(Looker::new(Some(camera))).await;
    let looked = desk.look(&[], false).await;
    assert_eq!(ids(&looked), ["bag", "pay"]);
    assert!(
        looked.screens[1]
            .not_drawn
            .as_ref()
            .unwrap()
            .contains("loading")
    );
}

#[tokio::test]
async fn a_question_about_a_part_stands_where_the_drawn_page_has_it() {
    let (camera, pages, served) = pretend_asking(
        r##"[{"selector":"#pay","words":"Pay","name":"Pay button","control":true,
             "x":39,"y":0,"width":39,"height":0}]"##,
        || {},
    );
    let desk = Desk::with(Looker::new(Some(camera))).await;
    let question = DesignCommand::Ask {
        design: desk.artifact.clone(),
        question: "Keep the address?".into(),
        screen: Some("bag".into()),
        part: Some("Pay button".into()),
        answers: Vec::new(),
        request_id: "ask".into(),
    };

    let answered = desk.answer(question).await;

    assert!(matches!(answered, Ok(DesignAnswer::Ask(_))), "{answered:?}");
    assert_eq!(pages.lock().unwrap().len(), 1);
    // The window refuses a page the preview did not give, for a part too.
    assert_eq!(
        served.lock().unwrap()[0],
        (desk.artifact.clone(), false, true)
    );
    let questions = desk.workspace().design_questions(&desk.artifact).unwrap();
    let locator = questions[0].pinned.as_ref().unwrap().locator.clone();
    assert!(
        matches!(&locator, FileLocator::Design { selector: Some(selector), .. } if selector == "#pay"),
        "{locator:?}"
    );
}
