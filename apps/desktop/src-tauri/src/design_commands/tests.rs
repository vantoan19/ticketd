//! `design open`, `save` and `look` through the real app channel, with the pretend
//! Harness behind the real Chat host and a test Workspace.
#![allow(clippy::panic, clippy::unwrap_used)] // Test setup and assertions.

use std::cell::Cell;
use std::fs;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use ticketd_chat_host::{ChatHost, EventKind, NativeTurnId, SendMode, TurnOutcome};
use ticketd_core::app_channel::{self, AppCommand, AppReply, CallerClaims, SessionSecret};
use ticketd_core::{
    AgentChanges, AgentHarness, ArtifactAttempt, ArtifactAttemptState, ArtifactRevision,
    ArtifactSource, ArtifactType, ChangeCheck, ChangeTarget, DesignAnswer, DesignCommand,
    DesignFaultKind, DesignLooked, DesignOpened, DesignOutcome, DesignSaved, Error, FileLocator,
    NewAgentRequest, NewArtifact, NewArtifactMember, NewChat, RunsWith, Workspace, WorkspaceGuard,
    WorkspaceSession,
};
use ticketd_test_support::chat::FakeAdapter;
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
}

impl Desk {
    async fn new() -> Self {
        Self::with(Looker::new(None)).await
    }

    async fn with(looker: Looker) -> Self {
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
                    chat: NewChat {
                        title: None,
                        harness: "codex".into(),
                        execution_folder: directory.path().to_string_lossy().into_owned(),
                        folder_managed: false,
                        links: Vec::new(),
                    },
                },
                &ChangeTarget::Artifact {
                    id: artifact.id.clone(),
                    version_id: artifact.version.id.clone(),
                },
            )
            .unwrap();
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
            chat: request.chat_id,
            artifact: artifact.id,
            v1: artifact.version.id,
            discussion,
        };
        desk.send("revise", "Make the total bigger").await;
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
        match self.answer(DesignCommand::Open { design }).await {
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
    assert_eq!(opened.starts_from.version_id, desk.v1);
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
    let current = {
        let mut workspace = desk.workspace();
        workspace
            .revise_artifact(
                "mine",
                &desk.artifact,
                ArtifactRevision {
                    expected_version_id: desk.v1.clone(),
                    members: members(&desk.directory.path().join("mine"), "<p>mine</p>"),
                    primary: Some("bag.html".into()),
                    agent: None,
                    note: None,
                },
            )
            .unwrap()
            .artifact
            .version
            .id
    };
    fs::write(opened.folder.join("bag.html"), "<p>theirs</p>").unwrap();

    let kept = desk.save("s1").await.unwrap();

    assert_eq!(kept.outcome, DesignOutcome::PersonDecides);
    assert_eq!(desk.save("s1").await.unwrap(), kept);
    assert_eq!(desk.versions(), 2);
    let ChangeCheck::ArtifactWaiting { attempt_id, .. } = desk.check() else {
        panic!("expected a waiting request, got {:?}", desk.check());
    };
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

/// Every page the window was sent to, as the preview server answered it.
type Fetched = Arc<Mutex<Vec<String>>>;

fn fetch(url: &tauri::Url) -> String {
    let address = format!("127.0.0.1:{}", url.port().unwrap());
    let mut stream = std::net::TcpStream::connect(&address).unwrap();
    write!(
        stream,
        "GET {} HTTP/1.1\r\nHost: {address}\r\n\r\n",
        url.path()
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer
}

/// A window that draws every page as the picture `PICTURE` with `report`, after `first`
/// ran once.
fn pretend(report: &'static str, first: impl Fn() + Send + Sync + 'static) -> (Camera, Fetched) {
    let fetched = Fetched::default();
    let pages = Arc::clone(&fetched);
    let first = Arc::new(first);
    let camera: Camera = Arc::new(move |shot| {
        let (pages, first) = (Arc::clone(&pages), Arc::clone(&first));
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                pages.lock().unwrap().push(fetch(&shot.url));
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
    (camera, fetched)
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
    let (camera, pages) = pretend(r#"{"errors":["total is not defined"]}"#, || {});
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
