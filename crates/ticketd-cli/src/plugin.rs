use std::{
    ffi::OsString,
    io::Write,
    path::{Path, PathBuf},
};

use ticketd_core::{
    app_channel::{self, AppReply, CallerClaims, SessionSecret},
    connector_setup::PluginConnectorId,
    plugins::{CheckReport, CheckTarget, bundle},
    source::ExtensionRegistry,
    terminal_ipc::{TerminalIpcError, endpoint_path_for_workspace, load_endpoint_metadata},
};

#[derive(Debug)]
pub(crate) struct FailedCheck;

impl std::fmt::Display for FailedCheck {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("plugin check has unresolved findings")
    }
}

impl std::error::Error for FailedCheck {}

pub(crate) fn pack(
    output: &mut impl Write,
    folder: &Path,
    file: Option<PathBuf>,
) -> Result<(), Box<dyn std::error::Error>> {
    let source = bundle::inspect_folder(folder)?;
    let path = file.unwrap_or_else(|| PathBuf::from(format!("{}.ticketd-plugin", source.name)));
    let report = bundle::pack(folder, &path)?;
    let result = serde_json::json!({
        "name": report.name,
        "path": path.to_string_lossy(),
        "warnings": report.warnings
    });
    writeln!(output, "{result}")?;
    Ok(())
}

pub(crate) fn check(
    output: &mut impl Write,
    origin: &super::Origin,
    target: OsString,
) -> Result<(), Box<dyn std::error::Error>> {
    let registry = ExtensionRegistry::device()?;
    let path = Path::new(&target);
    // A bundle always gets a static check, even if its plugin is installed.
    // A bare name selects an approval before a same-named folder.
    let archive = bundle::is_bundle(path) && !path.is_dir();
    let explicit =
        path.is_absolute() || path.parent().is_some_and(|parent| parent != Path::new(""));
    let installed = if !explicit
        && let Some(name) = path.to_str()
        && (!archive || !path.is_file())
        && ((!archive && !path.is_dir())
            || PluginConnectorId::from_hosted_name(name).is_some()
            || registry.plugins().has_check_name(name)?)
    {
        CheckTarget::Name(name.to_owned())
    } else {
        if archive && !path.try_exists()? {
            return Err(format!("Plugin bundle not found at {path:?}.").into());
        }
        let path = std::path::absolute(path)?;
        if archive || !registry.plugins().has_approved_folder(&path)? {
            let report = ticketd_core::plugins::read(&path, &registry)?;
            writeln!(output, "{}", serde_json::to_string(&report)?)?;
            return Ok(());
        }
        CheckTarget::Folder(path)
    };
    let workspace = match ticketd_core::test_workspace_env() {
        Some(path) => path,
        None => ticketd_core::default_workspace_path()?,
    };
    let endpoint =
        load_endpoint_metadata(&endpoint_path_for_workspace(&workspace)).map_err(channel_error)?;
    let proof = std::env::var(app_channel::SESSION_VARIABLE)
        .ok()
        .map(|proof| SessionSecret::parse(&proof).ok_or(TerminalIpcError::MissingSessionProof))
        .transpose()?;
    let claims = CallerClaims {
        chat_id: origin.chat_id.clone(),
        run_id: origin.automation_run_id.clone(),
        ..CallerClaims::default()
    };
    if proof.is_none() && claims != CallerClaims::default() {
        return Err(TerminalIpcError::MissingSessionProof.into());
    }
    let result = app_channel::check_plugin_endpoint(&endpoint, claims, proof, &installed)
        .map_err(channel_error)?;
    let report: CheckReport = match &result.reply {
        AppReply::Success { output } => serde_json::from_value(output.clone())?,
        AppReply::Error { message, .. } => return Err(message.clone().into()),
        AppReply::Waiting { .. } => return Err(
            "The plugin check did not finish. Check that the service is reachable and try again."
                .into(),
        ),
    };
    writeln!(output, "{}", serde_json::to_string(&report)?)?;
    output.flush()?;
    result.acknowledge_printed();
    if report.passed() {
        Ok(())
    } else {
        Err(FailedCheck.into())
    }
}

fn channel_error(error: TerminalIpcError) -> String {
    match error {
        TerminalIpcError::DesktopNotRunning => {
            "Open ticketd desktop for this Workspace and run the check again.".into()
        }
        other => other.to_string(),
    }
}
