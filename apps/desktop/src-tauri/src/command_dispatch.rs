//! The desktop routes each invocation to the module that owns it.

use std::collections::HashMap;

use tauri::{async_runtime, ipc::Invoke};

pub(crate) type CommandFamily<R = tauri::Wry> =
    (&'static [(&'static str, bool)], fn(Invoke<R>) -> bool);

macro_rules! command_family {
    (@blocking blocking) => { true };
    (@blocking) => { false };
    ($($command:ident $(: $blocking:ident)?),+ $(,)?) => {
        pub(super) const COMMAND_FAMILY: $crate::command_dispatch::CommandFamily = (
            &[$((stringify!($command), command_family!(@blocking $($blocking)?))),+],
            tauri::generate_handler![$($command),+],
        );
    };
}

use crate::browser::manager::is_scratch_window_label;
use crate::{
    agent_skills, attachment_commands, automation_commands, browser_commands, chat_commands,
    chat_drop, cli_status, codex_install_commands, codex_sign_in_commands, diagnostics_commands,
    document_commands, drive_commands, github_commands, graph_commands, html_preview,
    inbox_commands, instruction_commands, notification_permission, plan_commands,
    plan_record_commands, project_commands, pull_request_refresh, quick_capture,
    quick_capture_prefs, restore_points, review_commands, s3_commands, screen_capture,
    source_commands, sync_commands, tag_group_organizing_commands, terminal, ticket_commands,
    ticket_record_commands, updates, upgrade_progress, webview_report, workspace_commands,
    worktree_storage_commands,
};

const COMMAND_FAMILIES: &[CommandFamily] = &[
    agent_skills::COMMAND_FAMILY,
    attachment_commands::COMMAND_FAMILY,
    automation_commands::COMMAND_FAMILY,
    browser_commands::COMMAND_FAMILY,
    chat_commands::COMMAND_FAMILY,
    chat_drop::COMMAND_FAMILY,
    cli_status::COMMAND_FAMILY,
    codex_install_commands::COMMAND_FAMILY,
    codex_sign_in_commands::COMMAND_FAMILY,
    diagnostics_commands::COMMAND_FAMILY,
    document_commands::COMMAND_FAMILY,
    drive_commands::COMMAND_FAMILY,
    github_commands::COMMAND_FAMILY,
    graph_commands::COMMAND_FAMILY,
    html_preview::COMMAND_FAMILY,
    inbox_commands::COMMAND_FAMILY,
    instruction_commands::COMMAND_FAMILY,
    notification_permission::COMMAND_FAMILY,
    plan_commands::COMMAND_FAMILY,
    plan_record_commands::COMMAND_FAMILY,
    project_commands::COMMAND_FAMILY,
    pull_request_refresh::COMMAND_FAMILY,
    quick_capture::COMMAND_FAMILY,
    quick_capture_prefs::COMMAND_FAMILY,
    restore_points::COMMAND_FAMILY,
    review_commands::COMMAND_FAMILY,
    s3_commands::COMMAND_FAMILY,
    screen_capture::COMMAND_FAMILY,
    source_commands::COMMAND_FAMILY,
    sync_commands::COMMAND_FAMILY,
    tag_group_organizing_commands::COMMAND_FAMILY,
    terminal::COMMAND_FAMILY,
    ticket_commands::COMMAND_FAMILY,
    ticket_record_commands::COMMAND_FAMILY,
    updates::COMMAND_FAMILY,
    upgrade_progress::COMMAND_FAMILY,
    webview_report::COMMAND_FAMILY,
    workspace_commands::COMMAND_FAMILY,
    worktree_storage_commands::COMMAND_FAMILY,
];

pub(super) fn invoke_handler() -> impl Fn(Invoke<tauri::Wry>) -> bool + Send + Sync + 'static {
    dispatch(COMMAND_FAMILIES)
}

/// Run blocking desktop work without occupying the async executor.
pub(super) fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> async_runtime::JoinHandle<T> {
    let span = tracing::Span::current();
    let work = move || span.in_scope(work);
    match tokio::runtime::Handle::try_current() {
        Ok(runtime) => async_runtime::JoinHandle::Tokio(runtime.spawn_blocking(work)),
        Err(_) => async_runtime::spawn_blocking(work),
    }
}

pub(crate) fn is_trusted_ipc_webview(label: &str) -> bool {
    matches!(label, "main" | "quick-capture") || is_scratch_window_label(label)
}

pub(crate) fn dispatch<R: tauri::Runtime>(
    families: &'static [CommandFamily<R>],
) -> impl Fn(Invoke<R>) -> bool + Send + Sync + 'static {
    let handlers: HashMap<_, _> = families
        .iter()
        .flat_map(|(names, handle)| {
            names
                .iter()
                .map(move |&(name, blocking)| (name, (*handle, blocking)))
        })
        .collect();
    move |invoke| {
        if !is_trusted_ipc_webview(invoke.message.webview().label()) {
            invoke
                .resolver
                .reject("IPC commands are disabled for isolated webviews.");
            return true;
        }
        match handlers.get_key_value(invoke.message.command()) {
            Some((&name, &(handle, true))) => {
                // Decode arguments and resolve the response with the ordinary synchronous
                // wrapper, on the blocking pool. Borrowed Tauri state never crosses an await.
                let resolver = invoke.resolver.clone();
                let work = blocking(move || handle(invoke));
                async_runtime::spawn(async move {
                    match work.await {
                        Ok(true) => {}
                        Ok(false) => resolver.reject(format!("Command {name} not found")),
                        Err(error) => resolver.reject(crate::BridgeFailure::from(error)),
                    }
                });
                true
            }
            Some((_, &(handle, false))) => handle(invoke),
            None => false,
        }
    }
}

#[cfg(test)]
#[path = "command_contention_tests.rs"]
mod contention_tests;

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tauri::{
        WebviewWindowBuilder,
        ipc::{CallbackFn, InvokeBody},
        test::{
            INVOKE_KEY, MockRuntime, assert_ipc_response, mock_builder, mock_context, noop_assets,
        },
        webview::InvokeRequest,
    };

    use super::{CommandFamily, dispatch};

    #[tauri::command]
    fn read_example() -> u32 {
        7
    }

    #[tauri::command]
    async fn write_example(request_id: String) -> String {
        request_id
    }

    #[test]
    fn dispatch_routes_sync_and_async_commands_and_leaves_unknown_names_to_tauri() {
        const FAMILIES: &[CommandFamily<MockRuntime>] = &[
            (
                &[("read_example", false)],
                tauri::generate_handler![read_example],
            ),
            (
                &[("write_example", false)],
                tauri::generate_handler![write_example],
            ),
        ];
        let app = mock_builder()
            .invoke_handler(dispatch(FAMILIES))
            .build(mock_context(noop_assets()))
            .unwrap();
        let window = WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        let request = |name: &str, args| InvokeRequest {
            cmd: name.to_owned(),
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
        };
        assert_ipc_response(&window, request("read_example", json!({})), Ok(json!(7)));
        assert_ipc_response(
            &window,
            request("write_example", json!({"requestId": "write-1"})),
            Ok(json!("write-1")),
        );
        assert_ipc_response(
            &window,
            request("unregistered_example", json!({})),
            Err(json!("Command unregistered_example not found")),
        );
    }
}
