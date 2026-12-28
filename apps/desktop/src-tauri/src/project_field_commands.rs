//! A Project's workflow page: its fields and their options, and what changes them.

use crate::{BridgeFailure, open_workspace};
use ticketd_core::{
    FieldOptionRemoval, FieldType, ProjectField, ProjectFieldEdit, ProjectFieldRemoval,
    StatusPlace, TicketTagColor,
};

fn place<'a>(before: &'a Option<String>, after: &'a Option<String>) -> Option<StatusPlace<'a>> {
    before
        .as_deref()
        .map(StatusPlace::Before)
        .or_else(|| after.as_deref().map(StatusPlace::After))
}

#[tauri::command]
fn project_fields(project_id: String) -> Result<Vec<ProjectField>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.project_fields(&project_id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn add_project_field(
    project_id: String,
    name: String,
    kind: FieldType,
    on_cards: bool,
    before: Option<String>,
    after: Option<String>,
) -> Result<Vec<ProjectField>, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            let place = place(&before, &after);
            w.add_project_field(&project_id, &name, kind, on_cards, &[], place)
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn add_existing_project_field(
    project_id: String,
    field: String,
) -> Result<Vec<ProjectField>, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.add_existing_project_field(&project_id, &field, false, &[], None))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn edit_project_field(
    project_id: String,
    field: String,
    name: Option<String>,
    on_cards: Option<bool>,
    types: Option<Vec<String>>,
) -> Result<Vec<ProjectField>, BridgeFailure> {
    let edit = ProjectFieldEdit {
        name,
        on_cards,
        types,
    };
    open_workspace()
        .and_then(|mut w| w.edit_project_field(&project_id, &field, edit))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn move_project_field(
    project_id: String,
    field: String,
    before: Option<String>,
    after: Option<String>,
) -> Result<Vec<ProjectField>, BridgeFailure> {
    let Some(place) = place(&before, &after) else {
        return Err(BridgeFailure::plain("Name the field to move it beside."));
    };
    open_workspace()
        .and_then(|mut w| w.move_project_field(&project_id, &field, place))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn delete_project_field(
    project_id: String,
    field: String,
) -> Result<ProjectFieldRemoval, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.delete_project_field(&project_id, &field))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn restore_project_field(
    project_id: String,
    field: String,
) -> Result<Vec<ProjectField>, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.restore_project_field(&project_id, &field))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn add_field_option(
    project_id: String,
    field: String,
    name: String,
    color: TicketTagColor,
) -> Result<Vec<ProjectField>, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.add_field_option(&project_id, &field, &name, color, None))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn edit_field_option(
    project_id: String,
    field: String,
    option: String,
    name: Option<String>,
    color: Option<TicketTagColor>,
) -> Result<Vec<ProjectField>, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            w.edit_field_option(&project_id, &field, &option, name.as_deref(), color)
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn delete_field_option(
    project_id: String,
    field: String,
    option: String,
) -> Result<FieldOptionRemoval, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.delete_field_option(&project_id, &field, &option))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn restore_field_option(
    project_id: String,
    field: String,
    option: String,
) -> Result<Vec<ProjectField>, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.restore_field_option(&project_id, &field, &option))
        .map_err(BridgeFailure::from)
}

command_family![
    project_fields: blocking,
    add_project_field: blocking,
    add_existing_project_field: blocking,
    edit_project_field: blocking,
    move_project_field: blocking,
    delete_project_field: blocking,
    restore_project_field: blocking,
    add_field_option: blocking,
    edit_field_option: blocking,
    delete_field_option: blocking,
    restore_field_option: blocking,
];
