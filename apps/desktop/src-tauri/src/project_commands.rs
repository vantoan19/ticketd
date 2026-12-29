use crate::{BridgeFailure, folder_probe, open_workspace};
use ticketd_core::{
    Project, ProjectArchiveOutcome, ProjectFieldColumn, ProjectFieldEdit, ProjectFieldOverride,
    ProjectRemoteChange, ProjectStatusColumn, ProjectStatusSource,
};

/// Shared columns are read once for the Workspace. Each Project carries only its own.
#[derive(serde::Serialize)]
struct ListedProject {
    #[serde(flatten)]
    project: Project,
    status_source: ProjectStatusSource,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    statuses: Vec<ProjectStatusColumn>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    retained_status_names: std::collections::BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    fields: Vec<ProjectFieldColumn>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    field_overrides: Vec<ProjectFieldOverride>,
}

#[tauri::command]
fn list_projects() -> Result<Vec<ListedProject>, BridgeFailure> {
    open_workspace()
        .and_then(|w| {
            w.read(|w| {
                let mut statuses = w.project_status_catalog()?;
                let mut fields = w.project_field_columns()?;
                let mut overrides = w.project_field_overrides()?;
                Ok(w.list_projects()?
                    .into_iter()
                    .map(|project| ListedProject {
                        status_source: statuses
                            .project_sources
                            .remove(&project.id)
                            .unwrap_or(ProjectStatusSource::Workspace),
                        statuses: statuses
                            .project_statuses
                            .remove(&project.id)
                            .unwrap_or_default(),
                        retained_status_names: statuses
                            .retained_status_names
                            .remove(&project.id)
                            .unwrap_or_default(),
                        fields: fields.remove(&project.id).unwrap_or_default(),
                        field_overrides: overrides.remove(&project.id).unwrap_or_default(),
                        project,
                    })
                    .collect())
            })
        })
        .map_err(BridgeFailure::from)
}

/// Show a field on the Project's cards, or stop showing it.
#[tauri::command]
fn set_project_field_on_cards(
    project_id: String,
    field_id: String,
    on_cards: bool,
) -> Result<(), BridgeFailure> {
    let edit = ProjectFieldEdit {
        on_cards: Some(on_cards),
        ..Default::default()
    };
    open_workspace()
        .and_then(|mut w| w.edit_project_field(&project_id, &field_id, edit))
        .map(drop)
        .map_err(BridgeFailure::from)
}

/// The favicon a Project's folder ships, probed now and never stored. `None` when no
/// checkout has one, so the Project shows its letter tile.
#[tauri::command]
fn project_icon(id: String) -> Result<Option<folder_probe::Favicon>, BridgeFailure> {
    let project = open_workspace()
        .and_then(|w| w.show_project(&id))
        .map_err(BridgeFailure::from)?;
    Ok(std::iter::once(&project.path)
        .chain(&project.paths)
        .find_map(|path| folder_probe::favicon(std::path::Path::new(path))))
}

#[tauri::command]
fn detect_project_remote(path: String) -> ticketd_core::ProjectRemoteDetection {
    ticketd_core::detect_project_remote(std::path::Path::new(&path))
}

#[tauri::command]
fn create_project(
    name: String,
    path: String,
    remote: Option<String>,
) -> Result<Project, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.create_project_with_remote(&name, &path, remote.as_deref()))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn edit_project(
    id: String,
    name: String,
    path: String,
    remote: Option<String>,
    clear_remote: Option<bool>,
) -> Result<Project, BridgeFailure> {
    let remote = match (remote.as_deref(), clear_remote.unwrap_or(false)) {
        (Some(_), true) => {
            return Err(BridgeFailure::plain(
                "Choose one change to the Project remote.",
            ));
        }
        (Some(remote), false) => ProjectRemoteChange::Set(remote),
        (None, true) => ProjectRemoteChange::Clear,
        (None, false) => ProjectRemoteChange::Keep,
    };
    open_workspace()
        .and_then(|mut w| w.edit_project_with_remote(&id, &name, &path, remote))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn set_project_archived(
    id: String,
    archived: bool,
    expected_change: Option<String>,
) -> Result<ProjectArchiveOutcome, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.change_project_archive(&id, archived, expected_change.as_deref()))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn register_checkout(id: String, path: String) -> Result<Project, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.register_checkout(&id, &path))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn remove_checkout(id: String, path: String) -> Result<Project, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.remove_checkout(&id, &path))
        .map_err(BridgeFailure::from)
}

command_family![
    list_projects: blocking,
    register_checkout: blocking,
    remove_checkout: blocking,
    detect_project_remote: blocking,
    create_project: blocking,
    edit_project: blocking,
    set_project_archived: blocking,
    set_project_field_on_cards: blocking,
    project_icon: blocking,
];
