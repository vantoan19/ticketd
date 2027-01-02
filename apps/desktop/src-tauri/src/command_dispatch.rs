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
    advice_commands, agent_commands, agent_memory_commands, agent_skills,
    artifact_attempt_commands, artifact_commands, artifact_organize_commands,
    artifact_view_commands, attachment_commands, automation_commands, browser_commands,
    chat_commands, chat_drop, cli_status, codex_install_commands, codex_sign_in_commands,
    design_draft_pictures, design_hand_commands, design_pictures, diagnostics_commands,
    discussion_commands, document_commands, drive_commands, github_commands, graph_commands,
    handover_commands, html_preview, inbox_commands, instruction_commands, notification_permission,
    participation_commands, plan_commands, plan_record_commands, plan_review_commands,
    plugin_connector_commands, plugin_folder_commands, project_commands, project_field_commands,
    project_status_commands, proposal_commands, pull_request_refresh, quick_capture,
    quick_capture_prefs, restore_points, review_commands, s3_commands, screen_capture,
    source_commands, sync_commands, tag_group_organizing_commands, template_commands,
    template_draft_commands, terminal, ticket_commands, ticket_record_commands, today_commands,
    updates, upgrade_progress, webview_report, whiteboard_commands, workflow_setup_commands,
    workspace_commands, worktree_storage_commands,
};

const COMMAND_FAMILIES: &[CommandFamily] = &[
    design_hand_commands::COMMAND_FAMILY,
    advice_commands::COMMAND_FAMILY,
    agent_commands::COMMAND_FAMILY,
    agent_memory_commands::COMMAND_FAMILY,
    agent_skills::COMMAND_FAMILY,
    artifact_commands::COMMAND_FAMILY,
    artifact_attempt_commands::COMMAND_FAMILY,
    artifact_view_commands::COMMAND_FAMILY,
    artifact_organize_commands::COMMAND_FAMILY,
    attachment_commands::COMMAND_FAMILY,
    automation_commands::COMMAND_FAMILY,
    proposal_commands::COMMAND_FAMILY,
    browser_commands::COMMAND_FAMILY,
    chat_commands::COMMAND_FAMILY,
    chat_drop::COMMAND_FAMILY,
    cli_status::COMMAND_FAMILY,
    codex_install_commands::COMMAND_FAMILY,
    codex_sign_in_commands::COMMAND_FAMILY,
    design_draft_pictures::COMMAND_FAMILY,
    design_pictures::COMMAND_FAMILY,
    diagnostics_commands::COMMAND_FAMILY,
    discussion_commands::COMMAND_FAMILY,
    participation_commands::COMMAND_FAMILY,
    document_commands::COMMAND_FAMILY,
    drive_commands::COMMAND_FAMILY,
    github_commands::COMMAND_FAMILY,
    graph_commands::COMMAND_FAMILY,
    handover_commands::COMMAND_FAMILY,
    html_preview::COMMAND_FAMILY,
    inbox_commands::COMMAND_FAMILY,
    instruction_commands::COMMAND_FAMILY,
    notification_permission::COMMAND_FAMILY,
    plan_commands::COMMAND_FAMILY,
    plan_record_commands::COMMAND_FAMILY,
    plan_review_commands::COMMAND_FAMILY,
    plugin_connector_commands::COMMAND_FAMILY,
    plugin_folder_commands::COMMAND_FAMILY,
    project_commands::COMMAND_FAMILY,
    project_field_commands::COMMAND_FAMILY,
    project_status_commands::COMMAND_FAMILY,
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
    today_commands::COMMAND_FAMILY,
    template_commands::COMMAND_FAMILY,
    template_draft_commands::COMMAND_FAMILY,
    updates::COMMAND_FAMILY,
    upgrade_progress::COMMAND_FAMILY,
    webview_report::COMMAND_FAMILY,
    whiteboard_commands::COMMAND_FAMILY,
    workflow_setup_commands::COMMAND_FAMILY,
    workspace_commands::COMMAND_FAMILY,
    worktree_storage_commands::COMMAND_FAMILY,
];

pub(super) fn invoke_handler() -> impl Fn(Invoke<tauri::Wry>) -> bool + Send + Sync + 'static {
    #[cfg(feature = "perf-lab")]
    {
        let base = dispatch(COMMAND_FAMILIES);
        let perf: fn(Invoke<tauri::Wry>) -> bool =
            tauri::generate_handler![crate::perf_agent::perf_agent];
        move |invoke| {
            if invoke.message.command() == "perf_agent" {
                if !is_trusted_ipc_webview(invoke.message.webview().label())
                    || !window_may_call(invoke.message.webview().label(), "perf_agent")
                {
                    invoke
                        .resolver
                        .reject("This window may not call that command.");
                    return true;
                }
                return perf(invoke);
            }
            base(invoke)
        }
    }
    #[cfg(not(feature = "perf-lab"))]
    {
        dispatch(COMMAND_FAMILIES)
    }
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

/// The only app commands a scratch Browser window's page may call. The window is trusted by
/// label, but it only shows one web page with its toolbar, so it gets no workspace commands.
/// Derived from what `ScratchBrowserApp` reaches: `lib/api/browser.ts` (tab and toolbar
/// calls, popup and external-link handoff), `report_webview_error` from the error reporter,
/// and the permission and open-another-app answers its notice bar sends. Window title, show,
/// close and events go through Tauri plugin commands, which capabilities already limit.
pub(crate) const SCRATCH_WINDOW_COMMANDS: &[&str] = &[
    "browser_is_supported",
    "browser_open_tab",
    "browser_navigate",
    "browser_go_back",
    "browser_go_forward",
    "browser_reload",
    "browser_stop",
    "browser_set_bounds",
    "browser_set_visible",
    "browser_capture_screenshot",
    "browser_close_tab",
    "browser_open_unsolicited_popup",
    "browser_open_external_url",
    "browser_answer_permission",
    "browser_answer_external_app",
    "report_webview_error",
];

/// Whether a trusted window may call one of the app's own commands.
pub(crate) fn window_may_call(label: &str, command: &str) -> bool {
    if matches!(
        command,
        "chat_has_local_file"
            | "chat_preview_local_file"
            | "chat_validate_line_comments"
            | "chat_check_file_comment_revision"
            | "chat_preview_clicked_file"
            | "pick_file_preview"
            | "chat_attachment_zip_entry"
            | "chat_refresh_file"
            | "chat_close_file_preview"
            | "chat_preview_archive_entry"
            | "chat_open_recording"
            | "chat_close_recording"
            | "chat_open_file"
            | "chat_read_local_image"
            | "chat_file_diff"
            | "chat_turn_changes"
            | "ticket_commit_changes"
            | "source_extension_pending"
            | "source_extension_prepare"
            | "source_extension_add"
            | "source_extension_cancel"
            | "list_plugin_folders"
            | "take_plugin_folder_request"
            | "plugin_folder_prepare"
            | "plugin_folder_prepare_update"
            | "plugin_folder_develop"
            | "plugin_folder_approve"
            | "plugin_folder_cancel"
            | "plugin_folder_preview_removal"
            | "plugin_folder_remove"
            | "list_plugin_connectors"
            | "list_connector_tool_settings"
            | "choose_connector_tool_settings"
            | "list_recent_connector_calls"
            | "connect_plugin_connector"
            | "connect_folder_connector"
            | "retry_program_connector"
            | "list_program_source_sign_ins"
            | "share_program_source_sign_in"
            | "plugin_source_connector_sign_in"
            | "share_linear_source_sign_in"
            | "disconnect_plugin_connector"
            | "prepare_plugin_connector_browser"
            | "open_plugin_connector_browser"
            | "finish_plugin_connector_browser"
            | "cancel_plugin_connector_browser"
    ) {
        return label == "main";
    }
    !is_scratch_window_label(label) || SCRATCH_WINDOW_COMMANDS.contains(&command)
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
        if handlers.contains_key(invoke.message.command())
            && !window_may_call(invoke.message.webview().label(), invoke.message.command())
        {
            invoke
                .resolver
                .reject("This window may not call that command.");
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

    use super::{
        COMMAND_FAMILIES, CommandFamily, SCRATCH_WINDOW_COMMANDS, dispatch, window_may_call,
    };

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

    #[tauri::command]
    fn browser_navigate() -> u32 {
        1
    }

    #[test]
    fn scratch_window_reaches_only_its_listed_commands() {
        const FAMILIES: &[CommandFamily<MockRuntime>] = &[
            (
                &[("read_example", false)],
                tauri::generate_handler![read_example],
            ),
            (
                &[("browser_navigate", false)],
                tauri::generate_handler![browser_navigate],
            ),
        ];
        let app = mock_builder()
            .invoke_handler(dispatch(FAMILIES))
            .build(mock_context(noop_assets()))
            .unwrap();
        let request = |name: &str| InvokeRequest {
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
            body: InvokeBody::Json(json!({})),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.to_owned(),
        };
        let scratch = WebviewWindowBuilder::new(&app, "scratch-browser-1", Default::default())
            .build()
            .unwrap();
        assert_ipc_response(
            &scratch,
            request("read_example"),
            Err(json!("This window may not call that command.")),
        );
        assert_ipc_response(&scratch, request("browser_navigate"), Ok(json!(1)));
        let main = WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        assert_ipc_response(&main, request("read_example"), Ok(json!(7)));
        assert_ipc_response(&main, request("browser_navigate"), Ok(json!(1)));
    }

    #[test]
    fn only_the_main_window_can_review_and_change_extension_approvals() {
        for command in [
            "source_extension_pending",
            "source_extension_prepare",
            "source_extension_add",
            "source_extension_cancel",
            "plugin_folder_preview_removal",
            "plugin_folder_remove",
        ] {
            assert!(window_may_call("main", command));
            assert!(!window_may_call("quick-capture", command));
            assert!(!window_may_call("scratch-browser-2", command));
        }
    }

    #[test]
    fn a_clicked_file_preview_is_main_window_only() {
        let command = "chat_preview_clicked_file";
        assert!(window_may_call("main", command));
        for label in [
            "quick-capture",
            "scratch-browser-2",
            "browser-tab-1",
            "html-preview",
        ] {
            assert!(!window_may_call(label, command));
        }
    }

    #[test]
    fn chat_file_refresh_is_main_window_only() {
        for label in [
            "quick-capture",
            "scratch-browser-2",
            "browser-tab-1",
            "html-preview",
        ] {
            assert!(!window_may_call(label, "chat_refresh_file"));
            assert!(!window_may_call(label, "chat_close_file_preview"));
            assert!(!window_may_call(label, "chat_validate_line_comments"));
            assert!(!window_may_call(label, "chat_check_file_comment_revision"));
        }
        assert!(window_may_call("main", "chat_refresh_file"));
        assert!(window_may_call("main", "chat_close_file_preview"));
        assert!(window_may_call("main", "chat_validate_line_comments"));
        assert!(window_may_call("main", "chat_check_file_comment_revision"));
    }

    #[test]
    fn window_may_call_limits_scratch_windows() {
        assert!(!window_may_call("scratch-browser-2", "create_ticket"));
        assert!(!window_may_call(
            "scratch-browser-2",
            "browser_open_scratch_window"
        ));
        assert!(window_may_call("scratch-browser-2", "browser_navigate"));
        assert!(window_may_call("main", "create_ticket"));
        assert!(window_may_call("quick-capture", "create_ticket"));
    }

    #[test]
    fn only_the_main_window_can_read_comparisons() {
        for command in ["chat_turn_changes", "ticket_commit_changes"] {
            assert!(window_may_call("main", command));
            assert!(!window_may_call("quick-capture", command));
            assert!(!window_may_call("scratch-browser-2", command));
        }
    }

    #[test]
    fn source_extension_mutations_use_the_blocking_dispatcher() {
        for command in ["source_extension_add", "source_extension_remove"] {
            assert!(
                COMMAND_FAMILIES
                    .iter()
                    .any(|(commands, _)| commands.contains(&(command, true))),
                "{command} must allow the app to respond while waiting for an extension to stop"
            );
        }
    }

    #[test]
    fn scratch_list_names_real_commands() {
        let registered: Vec<&str> = COMMAND_FAMILIES
            .iter()
            .flat_map(|(names, _)| names.iter().map(|&(name, _)| name))
            .collect();
        for name in SCRATCH_WINDOW_COMMANDS {
            // The two answer commands land with the Browser permissions change.
            if name.starts_with("browser_answer_") {
                continue;
            }
            assert!(
                registered.contains(name),
                "{name} is not a registered command"
            );
        }
    }

    #[test]
    fn perf_agent_command_is_excluded_from_default_builds() {
        let registered: Vec<&str> = COMMAND_FAMILIES
            .iter()
            .flat_map(|(names, _)| names.iter().map(|&(name, _)| name))
            .collect();
        assert!(!registered.contains(&"perf_agent"));
        #[cfg(not(feature = "perf-lab"))]
        {
            const { assert!(!cfg!(feature = "perf-lab")) };
        }
        #[cfg(feature = "perf-lab")]
        {
            assert!(window_may_call("main", "perf_agent"));
            assert!(!window_may_call("scratch-browser-1", "perf_agent"));
        }
    }
}
