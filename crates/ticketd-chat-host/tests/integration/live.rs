//! What the live checks share: a host with the installed harnesses over a temporary
//! Workspace, and ways to wait for a Chat.
#![allow(clippy::unwrap_used, clippy::panic)] // test setup and assertions

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use ticketd_chat_host::{ChatHost, ChatView, HarnessAdapter, HostResources, registration};
use ticketd_core::{Chat, ChatItem, ChatMessage, ChatRole, NewChat, Workspace, WorkspaceSession};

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

pub fn workspace_file(temp: &Path) -> PathBuf {
    temp.join("ws").join("workspace.sqlite3")
}

/// The folder the Chat works in.
pub fn work_folder(temp: &Path) -> PathBuf {
    temp.join("folder")
}

/// The installed harness's adapter, as the app makes it.
pub fn adapter(harness: &str, temp: &Path) -> Arc<dyn HarnessAdapter> {
    let resources = HostResources {
        executable_directory: bridge_dir(temp),
        locator: None,
    };
    (registration(harness).unwrap().make_adapter)(&resources).unwrap()
}

/// A Chat on the first of `harnesses`, with the others installed beside it.
pub fn setup(harnesses: &[&str], temp: &Path) -> (ChatHost, Chat) {
    let path = workspace_file(temp);
    let folder = work_folder(temp);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::create_dir_all(&folder).unwrap();
    let chat = Workspace::open(&path)
        .unwrap()
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: harnesses[0].to_owned(),
                execution_folder: folder.to_str().unwrap().to_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    let adapters = harnesses
        .iter()
        .map(|harness| adapter(harness, temp))
        .collect();
    ticketd_chat_host::test_hooks::raise_input_checkout_timeout();
    let host = ChatHost::new(
        Arc::new(move || WorkspaceSession::for_file(&path)?.workspace()),
        adapters,
    )
    .unwrap();
    (host, chat)
}

/// Waits until the Chat `matches`, and fails if it shows a problem. Only the problem's
/// kind is printed: its words can hold paths.
pub async fn wait_for(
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
    let problem = view.live.problem.as_ref().map(|problem| {
        let all = format!("{problem:?}");
        all.split([' ', '(']).next().unwrap_or_default().to_owned()
    });
    assert_eq!(problem, None, "while waiting for {what}");
    view
}

pub fn turns(view: &ChatView) -> Vec<&ticketd_core::ChatTurn> {
    view.snapshot
        .items
        .iter()
        .filter_map(|item| match item {
            ChatItem::Turn(turn) => Some(turn),
            _ => None,
        })
        .collect()
}

pub fn messages(view: &ChatView, role: ChatRole) -> Vec<&ChatMessage> {
    view.snapshot
        .items
        .iter()
        .filter_map(|item| match item {
            ChatItem::Message(message) if message.role == role => Some(message),
            _ => None,
        })
        .collect()
}
