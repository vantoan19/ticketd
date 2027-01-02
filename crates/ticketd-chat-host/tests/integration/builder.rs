//! The Chat that builds a template is opened limited, and stays so (ADR 0119).
#![allow(clippy::unwrap_used)] // test setup and assertions

use std::path::Path;
use std::sync::Arc;

use crate::settle::settle;
use ticketd_chat_host::{SendMode, WorkspaceOpener};
use ticketd_core::{NewChat, Template, Workspace, WorkspaceSession};
use ticketd_test_support::chat::{FakeAdapter, chat_host_with_memory};
use ticketd_test_support::workspace::temp_workspace;

fn opener(path: &Path) -> WorkspaceOpener {
    let path = path.to_path_buf();
    Arc::new(move || WorkspaceSession::for_file(&path)?.workspace())
}

#[tokio::test(start_paused = true)]
async fn a_builders_chat_is_opened_draft_only_and_another_chat_is_not() {
    let (dir, path) = temp_workspace().unwrap();
    let mut workspace = Workspace::open(&path).unwrap();
    let mut chat = || {
        workspace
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
            .id
    };
    let (builder, ordinary) = (chat(), chat());
    let template = Template::read_draft(
        br#"{"ticketd":"template","format":1,"name":"Classes","version":1,"author":"Mika"}"#,
    )
    .unwrap();
    let draft = workspace
        .save_template_draft(None, None, &template)
        .unwrap();
    workspace
        .open_template_builder_chat(&draft.id, &builder)
        .unwrap();
    let fake = FakeAdapter::codex();
    let host = chat_host_with_memory(opener(&path), vec![Arc::new(fake.clone())]).unwrap();

    for id in [&builder, &ordinary] {
        host.send(id, None, "Evening classes", SendMode::Auto)
            .await
            .unwrap();
        settle(&host).await;
    }

    let opens = fake.opens();
    assert_eq!(opens.len(), 2);
    assert!(opens[0].draft_only);
    assert!(!opens[0].design_tool);
    assert!(opens[0].scratchpad.is_none());
    assert!(!opens[1].draft_only);
}
