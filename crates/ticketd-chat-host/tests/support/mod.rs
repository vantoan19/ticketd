use ticketd_chat_host::cli::CliStatus;

pub fn ready_cli() -> CliStatus {
    CliStatus {
        found: true,
        on_path: false,
        path: Some("/opt/ticketd/bin/ticketd".into()),
        version: Some("0.1.0".into()),
        version_matches: Some(true),
        workspace_path: None,
        workspace_matches: Some(true),
        app_version: "0.1.0".into(),
        app_workspace_path: None,
        suggested_directory: "~/.local/bin".into(),
    }
}
