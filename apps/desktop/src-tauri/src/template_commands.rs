//! Templates in the app. A template is passed as the text of its file and read
//! by core, so the app and `ticketd template` give the same result from it.

use crate::{BridgeFailure, open_workspace};
use ticketd_core::{
    Template, TemplateApply, TemplateChoice, TemplatePreview, TemplateUndone, built_in_templates,
};

fn read(file: &str) -> Result<Template, BridgeFailure> {
    Template::read(file.as_bytes()).map_err(|error| BridgeFailure::from(error.to_string()))
}

#[tauri::command]
fn template_library() -> Vec<String> {
    built_in_templates()
        .iter()
        .map(|file| (*file).to_owned())
        .collect()
}

#[tauri::command]
fn preview_template(
    file: String,
    choice: TemplateChoice,
) -> Result<TemplatePreview, BridgeFailure> {
    let template = read(&file)?;
    open_workspace()
        .and_then(|w| w.preview_template(&template, &choice))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn use_template(
    request_id: String,
    file: String,
    choice: TemplateChoice,
    basis: String,
) -> Result<TemplateApply, BridgeFailure> {
    let template = read(&file)?;
    open_workspace()
        .and_then(|mut w| w.use_template(&request_id, &template, &choice, &basis))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn undo_template(request_id: String, used: String) -> Result<TemplateUndone, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.undo_template(&request_id, &used))
        .map_err(BridgeFailure::from)
}

command_family![
    template_library,
    preview_template: blocking,
    use_template: blocking,
    undo_template: blocking,
];
