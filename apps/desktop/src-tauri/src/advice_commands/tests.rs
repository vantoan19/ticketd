#![allow(clippy::panic, clippy::unwrap_used)] // Test setup and assertions.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ticketd_chat_host::{ChatHost, SendMode};
use ticketd_core::app_channel::{self, AppCommand, AppReply, CallerClaims, SessionSecret};
use ticketd_core::{Advice, AdviceState, AgentChanges, NewChat, Workspace, WorkspaceSession};
use ticketd_test_support::chat::FakeAdapter;
use ticketd_test_support::workspace::temp_workspace;

use crate::app_channel::AppChannelServer;
use crate::extension_requests::ExtensionDialogs;

async fn command(path: &Path, proof: SessionSecret, words: &[&str]) -> AppReply {
    let path = path.to_owned();
    let command = AppCommand::new("advice", words.iter().map(|word| (*word).into()).collect());
    tokio::task::spawn_blocking(move || {
        app_channel::call(&path, CallerClaims::default(), proof, command)
            .unwrap()
            .reply
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn advice_commands_belong_to_the_authenticated_chat() {
    let (directory, path) = temp_workspace().unwrap();
    let mut workspace = Workspace::open(&path).unwrap();
    let adviser = workspace
        .create_agent(AgentChanges {
            name: Some("Reviewer".into()),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent;
    let agent = workspace
        .create_agent(AgentChanges {
            name: Some("Lead".into()),
            advisers: Some(vec![adviser.id.clone()]),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent;
    let mut create_chat = |harness: &str| {
        workspace
            .create_chat(
                None,
                NewChat {
                    title: None,
                    harness: harness.into(),
                    execution_folder: directory.path().to_string_lossy().into_owned(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap()
            .id
    };
    let lead = create_chat("codex");
    let other = create_chat("claude-code");
    workspace.set_agent_home(&agent.id, &lead, None).unwrap();
    drop(workspace);

    let session = WorkspaceSession::for_file(&path).unwrap();
    let codex = FakeAdapter::codex();
    let claude = FakeAdapter::claude();
    let opener_session = session.clone();
    let opener = Arc::new(move || opener_session.workspace());
    let host = ChatHost::new(
        opener.clone(),
        vec![Arc::new(codex.clone()), Arc::new(claude.clone())],
    )
    .unwrap();
    for (id, harness) in [(&lead, &codex), (&other, &claude)] {
        host.send(id, None, "Review this result", SendMode::Auto)
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(5), harness.wait_for_submissions(1))
            .await
            .unwrap();
    }
    tokio::time::timeout(Duration::from_secs(5), async {
        while session
            .workspace()
            .unwrap()
            .chat(&lead)
            .unwrap()
            .active_turn
            .is_none()
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let proof = codex.opens()[0].secret.unwrap();
    let other_proof = claude.opens()[0].secret.unwrap();
    let callers = host.clone();
    let _channel = AppChannelServer::start(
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
        vec![super::part(opener)],
    )
    .unwrap();

    let ask = ["ask", &adviser.id, "Where is the gap?", "advice-id"];
    let retry = ["retry", "advice-id"];
    let fake_proof = SessionSecret::generate();
    for words in [&ask[..], &retry[..]] {
        assert!(matches!(
            command(&path, fake_proof, words).await,
            AppReply::Error { code, .. } if code == "inactive_session"
        ));
    }
    assert!(
        session
            .workspace()
            .unwrap()
            .advice_asked_in(&lead)
            .unwrap()
            .is_empty()
    );

    let reply = command(&path, proof, &ask).await;
    let AppReply::Success { output } = reply else {
        panic!("expected Advice, got {reply:?}");
    };
    let advice: Advice = serde_json::from_value(output).unwrap();
    assert_eq!(advice.lead_chat_id, lead);
    assert_eq!(advice.state, AdviceState::Waiting);
    assert_eq!(
        session.workspace().unwrap().advice(&advice.id).unwrap().id,
        advice.id
    );
    {
        let mut workspace = session.workspace().unwrap();
        assert_eq!(
            workspace.dispatch_advice(0, 50, |_| false).unwrap().len(),
            1
        );
        workspace.settle_advice(50).unwrap();
        assert_eq!(
            workspace.advice(&advice.id).unwrap().state,
            AdviceState::TimedOut
        );
    }

    assert!(matches!(
        command(&path, other_proof, &retry).await,
        AppReply::Error { message, .. } if message.contains("that request for advice is unknown")
    ));
    let reply = command(&path, proof, &retry).await;
    let AppReply::Success { output } = reply else {
        panic!("expected retried Advice, got {reply:?}");
    };
    let retried: Advice = serde_json::from_value(output).unwrap();
    assert_eq!(retried.id, advice.id);
    assert_eq!(retried.attempt, 2);
    assert_eq!(retried.state, AdviceState::Waiting);
}
