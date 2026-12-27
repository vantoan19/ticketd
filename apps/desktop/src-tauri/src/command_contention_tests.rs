use std::{
    env,
    process::Command,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

use serde_json::json;
use tauri::{
    Emitter, Listener, State, WebviewWindowBuilder,
    ipc::{CallbackFn, InvokeBody},
    test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder, mock_context, noop_assets},
    webview::InvokeRequest,
};
use ticketd_core::{AutomationExample, NewChat, Workspace, WorkspaceSession};

use super::{CommandFamily, dispatch};
use crate::BridgeFailure;
use crate::{
    automation_commands, automation_runner::AutomationRunner, chat_commands, chats::Chats,
};

struct Storage {
    reader: Mutex<Workspace>,
    writer: Mutex<Workspace>,
    reference: String,
    writing: mpsc::Sender<()>,
}

#[tauri::command]
fn write_update(storage: State<'_, Storage>, brief: String) -> Result<String, BridgeFailure> {
    let mut writer = storage.writer.lock()?;
    let _ = storage.writing.send(());
    Ok(writer.add_activity(&storage.reference, &brief, None)?.brief)
}

#[tauri::command]
fn workspace_change_token(storage: State<'_, Storage>) -> Result<i64, BridgeFailure> {
    Ok(storage.reader.lock()?.change_token()?)
}

fn request(cmd: &str, args: serde_json::Value) -> InvokeRequest {
    InvokeRequest {
        cmd: cmd.into(),
        callback: CallbackFn(0),
        error: CallbackFn(1),
        url: if cfg!(windows) {
            "http://tauri.localhost"
        } else {
            "tauri://localhost"
        }
        .parse()
        .unwrap(),
        body: InvokeBody::Json(args),
        headers: Default::default(),
        invoke_key: INVOKE_KEY.to_owned(),
    }
}

#[test]
fn a_held_workspace_write_keeps_change_polls_and_chat_events_responsive() {
    // Tauri owns one global runtime. Give the test an isolated process and exactly one
    // async worker so a blocking invoke reliably demonstrates the starvation.
    const CHILD: &str = "TICKETD_TEST_COMMAND_CONTENTION_CHILD";
    if env::var_os(CHILD).is_none() {
        let status = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "command_dispatch::contention_tests::a_held_workspace_write_keeps_change_polls_and_chat_events_responsive",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    tauri::async_runtime::set(runtime.handle().clone());

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut writer = Workspace::open(&path).unwrap();
    let reference = writer
        .create_ticket("Lock held by another connection")
        .unwrap()
        .reference;
    let chat_id = writer
        .create_chat(
            None,
            NewChat {
                title: Some("Archive after release".into()),
                harness: "codex".into(),
                execution_folder: dir.path().to_string_lossy().into_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap()
        .id;
    let automation_id = writer
        .create_example_automation(AutomationExample::WeeklySummary)
        .unwrap()
        .id;
    let other = rusqlite::Connection::open(&path).unwrap();
    other.execute_batch("PRAGMA journal_mode = WAL").unwrap();
    let reader = Workspace::open(&path).unwrap();
    let (writing, started) = mpsc::channel();
    let session = WorkspaceSession::for_file(&path).unwrap();
    let open_workspace: ticketd_chat_host::WorkspaceOpener = Arc::new({
        let writing = writing.clone();
        move || {
            let workspace = session.workspace()?;
            let _ = writing.send(());
            Ok(workspace)
        }
    });
    let chats = Chats::new(Arc::clone(&open_workspace), Vec::new(), Vec::new(), None);
    let runner = AutomationRunner::new(Arc::clone(&chats), open_workspace, Arc::new(|_| Ok(())));
    runtime.block_on(async { runner.get().unwrap() });
    for _ in started.try_iter() {}
    const FAMILIES: &[CommandFamily<MockRuntime>] = &[
        (
            &[("write_update", true)],
            tauri::generate_handler![write_update],
        ),
        (
            &[("workspace_change_token", true)],
            tauri::generate_handler![workspace_change_token],
        ),
        (
            &[("chat_set_retention", false), ("automation_delete", false)],
            tauri::generate_handler![
                chat_commands::chat_set_retention,
                automation_commands::automation_delete
            ],
        ),
    ];
    let app = mock_builder()
        .manage(Storage {
            reader: Mutex::new(reader),
            writer: Mutex::new(writer),
            reference,
            writing,
        })
        .manage(chat_commands::ChatBridge::for_test(chats))
        .manage(runner)
        .invoke_handler(dispatch(FAMILIES))
        .build(mock_context(noop_assets()))
        .unwrap();
    let window = WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    let (chat_seen, events) = mpsc::channel();
    app.listen("ticketd://chat", move |event| {
        chat_seen.send(event.payload().to_owned()).unwrap()
    });
    for (command, args, response) in [
        (
            "write_update",
            json!({"brief": "Saved after release"}),
            json!("Saved after release"),
        ),
        (
            "chat_set_retention",
            json!({"chatId": chat_id, "retention": "archive"}),
            json!(null),
        ),
        (
            "automation_delete",
            json!({"id": automation_id}),
            json!(null),
        ),
    ] {
        let before = get_ipc_response(&window, request("workspace_change_token", json!({})))
            .unwrap()
            .deserialize::<i64>()
            .unwrap();
        other.execute_batch("BEGIN IMMEDIATE").unwrap();

        std::thread::scope(|threads| {
            let window = &window;
            let pending = threads.spawn(move || get_ipc_response(window, request(command, args)));
            let started_while_locked = started.recv_timeout(Duration::from_secs(3));
            let (poll_done, poll) = mpsc::channel();
            threads.spawn(move || {
                poll_done
                    .send(get_ipc_response(
                        window,
                        request("workspace_change_token", json!({})),
                    ))
                    .unwrap()
            });
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(
                async move { handle.emit("ticketd://chat", "delta").unwrap() },
            );
            let polled_while_locked = poll.recv_timeout(Duration::from_secs(2));
            let chat_while_locked = events.recv_timeout(Duration::from_secs(2));
            let wrote_while_locked = pending.is_finished();
            other.execute_batch("COMMIT").unwrap();
            started_while_locked.expect(command);
            assert!(
                !wrote_while_locked,
                "{command} wrote while another writer held the lock"
            );
            assert_eq!(
                polled_while_locked
                    .expect(command)
                    .unwrap()
                    .deserialize::<i64>()
                    .unwrap(),
                before,
                "{command} change poll while write is locked"
            );
            assert_eq!(chat_while_locked.expect(command), "\"delta\"");
            assert_eq!(
                pending
                    .join()
                    .unwrap()
                    .unwrap()
                    .deserialize::<serde_json::Value>()
                    .unwrap(),
                response,
                "{command} response after release"
            );
        });
        for _ in started.try_iter() {}
    }
    let workspace = Workspace::open(&path).unwrap();
    assert!(workspace.chat(&chat_id).unwrap().archived);
    assert!(workspace.automation(&automation_id).is_err());
    let rejected =
        get_ipc_response(&window, request("write_update", json!({"brief":" "}))).unwrap_err();
    assert_eq!(
        rejected,
        json!({
            "code": "failed",
            "index": null,
            "message": "activity brief must not be empty"
        })
    );
}
