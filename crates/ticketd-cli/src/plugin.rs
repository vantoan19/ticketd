use std::{ffi::OsString, io::Write, path::Path};

use ticketd_core::{
    app_channel::{self, AppReply, CallerClaims, SessionSecret},
    plugins::{CheckReport, CheckTarget},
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

pub(crate) fn check(
    output: &mut impl Write,
    origin: &super::Origin,
    target: OsString,
) -> Result<(), Box<dyn std::error::Error>> {
    let registry = ExtensionRegistry::device()?;
    let path = Path::new(&target);
    // Bare names select an approval even if the working directory has a folder
    // with the same name. Use an explicit path to select that folder.
    let installed =
        if path.is_absolute() || path.parent().is_some_and(|parent| parent != Path::new("")) {
            let folder = std::path::absolute(path)?;
            if !registry.plugins().has_approved_folder(&folder)? {
                let report = ticketd_core::plugins::read(&folder, &registry)?;
                writeln!(output, "{}", serde_json::to_string(&report)?)?;
                return Ok(());
            }
            CheckTarget::Folder(folder)
        } else {
            // Accept the existing bare relative-folder syntax if no approval has
            // this exact name. An explicit ./ path can always disambiguate.
            let name = target
                .into_string()
                .map_err(|_| "Use an explicit path to select this folder.")?;
            let selector = CheckTarget::Name(name.clone());
            let folder = Path::new(&name);
            if !registry.plugins().has_check_name(&name)? && folder.is_dir() {
                let folder = std::path::absolute(folder)?;
                if registry.plugins().has_approved_folder(&folder)? {
                    CheckTarget::Folder(folder)
                } else {
                    let report = ticketd_core::plugins::read(&folder, &registry)?;
                    writeln!(output, "{}", serde_json::to_string(&report)?)?;
                    return Ok(());
                }
            } else {
                selector
            }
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
