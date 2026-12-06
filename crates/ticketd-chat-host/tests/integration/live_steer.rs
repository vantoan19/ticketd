//! Live steering checks through the real Chat host and the installed harness CLIs.
//!
//! These contact real harnesses (and spend a little model quota), so every test is
//! ignored. Run one explicitly, for example
//! `cargo test -p ticketd-chat-host --test integration live_steer -- --ignored --nocapture`.
//! Claude Code needs the packaged bridge: set `TICKETD_LIVE_BRIDGE_DIR` to the folder
//! that holds `ticketd-chat-bridge-claude-<triple>` after `npm run build:bridge`
//! (the test copies it under the name the host looks for).
#![allow(clippy::unwrap_used, clippy::panic)] // test setup and assertions

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use ticketd_chat_host::{
    Activity, ChatHost, ChatView, HostResources, SendMode, StartSettings, registration,
};
use ticketd_core::{
    Chat, ChatItem, ChatMessage, ChatRole, ChatSubmissionIntent, ChatTurnState, NewChat, Workspace,
    WorkspaceSession,
};

const LONG_PROMPT: &str = "Run the shell command `python3 -c \"import time; time.sleep(40)\"` in the foreground (never in the background; \
give it a 120000 ms timeout) and wait for it to finish. Then reply with exactly the words BASE-DONE and nothing else.";
const STEER: &str = "Also add the word STEER-OK-7 to your final reply.";

fn bridge_dir(temp: &Path) -> Option<PathBuf> {
    let source = std::env::var("TICKETD_LIVE_BRIDGE_DIR").ok()?;
    let found = fs::read_dir(source)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("ticketd-chat-bridge-claude"))
        })?;
    let folder = temp.join("bridge");
    fs::create_dir_all(&folder).unwrap();
    fs::copy(
        &found,
        folder.join(format!(
            "{}{}",
            ticketd_chat_host::BRIDGE_SIDECAR_NAME,
            std::env::consts::EXE_SUFFIX
        )),
    )
    .unwrap();
    Some(folder)
}

fn setup(harness: &str, temp: &Path) -> (ChatHost, Chat) {
    let workspace = temp.join("ws");
    let folder = temp.join("folder");
    fs::create_dir_all(&workspace).unwrap();
    fs::create_dir_all(&folder).unwrap();
    let path = workspace.join("workspace.sqlite3");
    let chat = Workspace::open(&path)
        .unwrap()
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: harness.to_owned(),
                execution_folder: folder.to_str().unwrap().to_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    let resources = HostResources {
        executable_directory: bridge_dir(temp),
    };
    let adapter = (registration(harness).unwrap().make_adapter)(&resources).unwrap();
    let host = ChatHost::new(
        Arc::new(move || WorkspaceSession::for_file(&path)?.workspace()),
        vec![adapter],
    )
    .unwrap();
    (host, chat)
}

async fn wait_for(
    host: &ChatHost,
    chat: &Chat,
    what: &str,
    limit: Duration,
    matches: impl Fn(&ChatView) -> bool,
) -> ChatView {
    let result = tokio::time::timeout(limit, async {
        loop {
            let (view, mut updates) = host.attach(&chat.id).await.unwrap();
            if view.live.problem.is_some() || matches(&view) {
                return view;
            }
            updates.next().await.unwrap();
        }
    })
    .await;
    let view = result.unwrap_or_else(|_| panic!("timed out waiting for {what}"));
    assert_eq!(view.live.problem, None, "while waiting for {what}");
    view
}

fn turns(view: &ChatView) -> Vec<&ticketd_core::ChatTurn> {
    view.snapshot
        .items
        .iter()
        .filter_map(|item| match item {
            ChatItem::Turn(turn) => Some(turn),
            _ => None,
        })
        .collect()
}

fn messages(view: &ChatView, role: ChatRole) -> Vec<&ChatMessage> {
    view.snapshot
        .items
        .iter()
        .filter_map(|item| match item {
            ChatItem::Message(message) if message.role == role => Some(message),
            _ => None,
        })
        .collect()
}

fn dump(label: &str, view: &ChatView) {
    eprintln!("== {label}: steering={:?}", view.live.steering);
    for item in &view.snapshot.items {
        match item {
            ChatItem::Turn(turn) => eprintln!(
                "  turn {} state={:?} ending={:?} native={:?} detail={:?} problem={:?}",
                turn.id, turn.state, turn.ending, turn.native_turn_id, turn.detail, turn.problem
            ),
            ChatItem::Message(message) => eprintln!(
                "  {:?} queued={} turn={:?} text={:?} attempts={:?}",
                message.role,
                message.queued,
                message.turn_id,
                message.text,
                message
                    .attempts
                    .iter()
                    .map(|a| (a.intent, a.delivery, a.turn_id.clone(), a.detail.clone()))
                    .collect::<Vec<_>>()
            ),
            ChatItem::Notice(notice) => eprintln!("  notice {:?}", notice.text),
            other => eprintln!("  other {:.300}", format!("{other:?}")),
        }
    }
}

/// Starts a long turn and returns once its tool is running and steering is offered.
async fn start_long_turn(host: &ChatHost, chat: &Chat, harness: &str) {
    let permission = if harness == "claude-code" {
        "bypassPermissions"
    } else {
        "full-access"
    };
    host.start_with(
        &chat.id,
        StartSettings {
            permission: Some(permission.to_owned()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    host.send(&chat.id, None, LONG_PROMPT, SendMode::Auto)
        .await
        .unwrap();
    wait_for(
        host,
        chat,
        "a running turn that can be steered",
        Duration::from_secs(120),
        |view| {
            view.live.steering.is_some()
                && turns(view)
                    .iter()
                    .any(|turn| turn.state == ChatTurnState::Active)
        },
    )
    .await;
    // Let the harness get into the `sleep` call.
    tokio::time::sleep(Duration::from_secs(8)).await;
}

/// A steer sent mid-turn stays in the same Turn and is read by the harness.
async fn steer_stays_in_the_turn(harness: &str) {
    let temp = tempfile::tempdir().unwrap();
    let (host, chat) = setup(harness, temp.path());
    start_long_turn(&host, &chat, harness).await;
    host.send(&chat.id, None, STEER, SendMode::Auto)
        .await
        .unwrap();
    let view = wait_for(
        &host,
        &chat,
        "the turn to settle",
        Duration::from_secs(240),
        |view| {
            let all = turns(view);
            !all.is_empty()
                && all.iter().all(|turn| turn.state != ChatTurnState::Active)
                && view.live.activity == Activity::Idle
        },
    )
    .await;
    dump(&format!("{harness} steer"), &view);
    assert!(host.quit().await.is_empty());

    let all = turns(&view);
    assert_eq!(all.len(), 1, "a steer must not start a second Turn");
    assert_eq!(all[0].state, ChatTurnState::Completed);
    let steer = messages(&view, ChatRole::User)
        .into_iter()
        .find(|message| message.text == STEER)
        .unwrap();
    assert!(!steer.queued, "the steer left the queue");
    assert!(
        steer
            .attempts
            .iter()
            .any(|attempt| attempt.intent == ChatSubmissionIntent::Steer),
        "the steer was submitted as a steer: {:?}",
        steer.attempts
    );
    assert!(
        steer
            .attempts
            .iter()
            .all(|attempt| attempt.intent == ChatSubmissionIntent::Steer),
        "the steer was never sent as a new turn"
    );
    let reply: String = messages(&view, ChatRole::Assistant)
        .iter()
        .map(|message| message.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        reply.contains("STEER-OK-7"),
        "the harness read the steer: {reply:?}"
    );
}

/// Stop right after a steer: the unread steer is never sent again by itself.
async fn stop_does_not_resend_an_unread_steer(harness: &str) {
    let temp = tempfile::tempdir().unwrap();
    let (host, chat) = setup(harness, temp.path());
    start_long_turn(&host, &chat, harness).await;
    host.send(&chat.id, None, STEER, SendMode::Auto)
        .await
        .unwrap();
    host.stop(&chat.id).await.unwrap();
    wait_for(
        &host,
        &chat,
        "the stopped turn to end",
        Duration::from_secs(90),
        |view| {
            view.live.activity == Activity::Idle
                && turns(view)
                    .iter()
                    .all(|turn| turn.state != ChatTurnState::Active)
        },
    )
    .await;
    // Anything the host resent by itself would start a turn by now.
    tokio::time::sleep(Duration::from_secs(20)).await;
    let (view, _) = host.attach(&chat.id).await.unwrap();
    dump(&format!("{harness} stop"), &view);
    assert!(host.quit().await.is_empty());

    assert_eq!(turns(&view).len(), 1, "no turn started after Stop");
    assert_ne!(turns(&view)[0].state, ChatTurnState::Active);
    let steer = messages(&view, ChatRole::User)
        .into_iter()
        .find(|message| message.text == STEER)
        .unwrap();
    assert!(
        steer
            .attempts
            .iter()
            .all(|attempt| attempt.intent == ChatSubmissionIntent::Steer),
        "the steer was never sent as a new turn: {:?}",
        steer.attempts
    );
    assert_eq!(view.live.activity, Activity::Idle);
}

macro_rules! live {
    ($name:ident, $harness:literal) => {
        mod $name {
            #[tokio::test]
            #[ignore = "contacts the live installed harness; run explicitly with --ignored"]
            async fn steer_stays_in_the_turn() {
                super::steer_stays_in_the_turn($harness).await;
            }

            #[tokio::test]
            #[ignore = "contacts the live installed harness; run explicitly with --ignored"]
            async fn stop_does_not_resend_an_unread_steer() {
                super::stop_does_not_resend_an_unread_steer($harness).await;
            }
        }
    };
}

live!(live_steer_codex, "codex");
live!(live_steer_claude, "claude-code");
live!(live_steer_antigravity, "antigravity");
