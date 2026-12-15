use std::{
    env,
    process::Command,
    sync::{Mutex, mpsc},
    time::Duration,
};

use serde_json::json;
use tauri::{
    Emitter, Listener, State, WebviewWindowBuilder,
    ipc::{CallbackFn, InvokeBody},
    test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder, mock_context, noop_assets},
    webview::InvokeRequest,
};
use ticketd_core::Workspace;

use super::{CommandFamily, dispatch};
use crate::BridgeFailure;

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
    let other = rusqlite::Connection::open(&path).unwrap();
    other.execute_batch("PRAGMA journal_mode = WAL").unwrap();
    let reader = Workspace::open(&path).unwrap();
    let before = reader.change_token().unwrap();
    let (writing, started) = mpsc::channel();
    const FAMILIES: &[CommandFamily<MockRuntime>] = &[
        (
            &[("write_update", true)],
            tauri::generate_handler![write_update],
        ),
        (
            &[("workspace_change_token", true)],
            tauri::generate_handler![workspace_change_token],
        ),
    ];
    let app = mock_builder()
        .manage(Storage {
            reader: Mutex::new(reader),
            writer: Mutex::new(writer),
            reference,
            writing,
        })
        .invoke_handler(dispatch(FAMILIES))
        .build(mock_context(noop_assets()))
        .unwrap();
    let window = WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    let (chat_seen, chat) = mpsc::channel();
    app.listen("ticketd://chat", move |event| {
        chat_seen.send(event.payload().to_owned()).unwrap()
    });
    other.execute_batch("BEGIN IMMEDIATE").unwrap();

    std::thread::scope(|threads| {
        let pending = threads.spawn(|| {
            get_ipc_response(
                &window,
                request("write_update", json!({"brief":"Saved after release"})),
            )
        });
        started.recv_timeout(Duration::from_secs(3)).unwrap();
        let (poll_done, poll) = mpsc::channel();
        let reader = &window;
        threads.spawn(move || {
            poll_done
                .send(get_ipc_response(
                    reader,
                    request("workspace_change_token", json!({})),
                ))
                .unwrap()
        });
        let handle = app.handle().clone();
        tauri::async_runtime::spawn(async move { handle.emit("ticketd://chat", "delta").unwrap() });
        let polled_while_locked = poll.recv_timeout(Duration::from_secs(2));
        let chat_while_locked = chat.recv_timeout(Duration::from_secs(2));
        let wrote_while_locked = pending.is_finished();
        other.execute_batch("COMMIT").unwrap();
        assert_eq!(
            pending
                .join()
                .unwrap()
                .unwrap()
                .deserialize::<String>()
                .unwrap(),
            "Saved after release"
        );
        assert!(!wrote_while_locked);
        assert_eq!(
            polled_while_locked
                .expect("change poll while write is locked")
                .unwrap()
                .deserialize::<i64>()
                .unwrap(),
            before
        );
        assert_eq!(
            chat_while_locked.expect("Chat event while write is locked"),
            "\"delta\""
        );
    });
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
