//! What a Chat's programs leave behind: nothing once ticketd saw them exit, and evidence
//! that outlives ticketd when it did not.
#![allow(clippy::unwrap_used)] // test setup and assertions

use std::path::Path;
use std::sync::Arc;

use crate::settle::settle;
use ticketd_chat_host::{ChatHost, CloseOutcome, SendMode, WorkspaceOpener};
use ticketd_core::{NewChat, Workspace, WorkspaceSession};
use ticketd_test_support::chat::{FakeAdapter, chat_host_with_memory};
use ticketd_test_support::workspace::temp_workspace;

fn opener(path: &Path) -> WorkspaceOpener {
    let path = path.to_path_buf();
    Arc::new(move || WorkspaceSession::for_file(&path)?.workspace())
}

struct Fixture {
    _dir: tempfile::TempDir,
    path: std::path::PathBuf,
    fake: FakeAdapter,
    host: ChatHost,
    chat: String,
}

impl Fixture {
    /// A Chat with one message sent, so its program is running.
    async fn running() -> Self {
        let (dir, path) = temp_workspace().unwrap();
        let chat = Workspace::open(&path)
            .unwrap()
            .create_chat(
                None,
                NewChat {
                    title: None,
                    harness: "codex".to_owned(),
                    execution_folder: dir.path().to_str().unwrap().to_owned(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap()
            .id;
        let fake = FakeAdapter::codex();
        let host = chat_host_with_memory(opener(&path), vec![Arc::new(fake.clone())]).unwrap();
        let fixture = Self {
            _dir: dir,
            path,
            fake,
            host,
            chat,
        };
        fixture.send("first").await;
        fixture
    }

    async fn send(&self, text: &str) {
        self.host
            .send(&self.chat, None, text, SendMode::Auto)
            .await
            .unwrap();
        settle(&self.host).await;
    }

    fn may_be_live(&self) -> bool {
        Workspace::open(&self.path)
            .unwrap()
            .chat_program_marks(&self.chat)
            .unwrap()
            .may_be_live()
            .unwrap()
    }

    fn cannot_confirm_exits(&self) {
        self.fake.set_close_outcome(CloseOutcome::Unconfirmed {
            reason: "child processes may remain".to_owned(),
        });
    }
}

#[tokio::test(start_paused = true)]
async fn a_program_that_is_closed_leaves_no_mark() {
    let f = Fixture::running().await;
    assert!(f.may_be_live());

    assert_eq!(f.host.quit().await, []);

    assert!(!f.may_be_live());
}

#[tokio::test(start_paused = true)]
async fn a_program_whose_exit_is_unconfirmed_is_still_marked_after_a_restart() {
    let f = Fixture::running().await;
    f.cannot_confirm_exits();
    assert_eq!(f.host.quit().await.len(), 1);

    let _restarted =
        chat_host_with_memory(opener(&f.path), vec![Arc::new(FakeAdapter::codex())]).unwrap();

    assert!(f.may_be_live());
}

#[tokio::test(start_paused = true)]
async fn a_lost_program_is_closed_and_the_chat_opens_again_on_the_next_message() {
    let f = Fixture::running().await;

    f.fake.lose_process().await;
    settle(&f.host).await;
    assert!(!f.may_be_live());

    f.send("again").await;
    assert_eq!(f.fake.opens().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_lost_program_that_cannot_be_confirmed_stays_marked_without_blocking_the_chat() {
    let f = Fixture::running().await;
    f.cannot_confirm_exits();

    f.fake.lose_process().await;
    settle(&f.host).await;
    f.send("again").await;

    assert_eq!(f.fake.opens().len(), 2);
    assert!(f.may_be_live());
}
