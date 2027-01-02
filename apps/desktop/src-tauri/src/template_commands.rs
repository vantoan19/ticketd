//! Templates in the app. A template is passed as the text of its file and read
//! by core, so the app and `ticketd template` give the same result from it.

use std::{collections::BTreeSet, fs::File, path::Path};

use crate::{BridgeFailure, open_workspace};
use serde::{Deserialize, Serialize};
use ticketd_core::{
    PrivateText, Template, TemplateApply, TemplateChoice, TemplateError, TemplateFrom,
    TemplatePreview, TemplateSource, TemplateUndone, built_in_templates,
};

/// What a file holds, or why it can't be opened. A newer file has its own
/// answer, because updating ticketd helps there and nowhere else.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum TemplateFile {
    Read {
        file: String,
    },
    Newer {
        message: String,
    },
    Refused {
        message: String,
        details: Option<String>,
    },
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub(crate) struct SavedFile {
    id: String,
    file: String,
}

/// A template made from this Workspace, and the texts in it that are perhaps private.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub(crate) struct TemplateBuilt {
    // Without the private texts, except those asked to be kept.
    file: String,
    found: Vec<PrivateText>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum TemplateOf {
    Everything,
    Type { name: String },
    Project { id: String },
    Draft { id: String },
}

impl From<TemplateOf> for TemplateSource {
    fn from(of: TemplateOf) -> Self {
        match of {
            TemplateOf::Everything => Self::Everything,
            TemplateOf::Type { name } => Self::Type(name),
            TemplateOf::Project { id } => Self::Project(id),
            TemplateOf::Draft { id } => Self::Draft(id),
        }
    }
}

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

fn open_file(path: &Path) -> TemplateFile {
    let read = File::open(path)
        .map_err(TemplateError::from)
        .and_then(Template::read_from)
        .and_then(|template| {
            template
                .write()
                .map_err(|error| TemplateError::Damaged(error.to_string()))
        });
    match read {
        Ok(file) => TemplateFile::Read { file },
        Err(error @ TemplateError::Format(_)) => TemplateFile::Newer {
            message: error.to_string(),
        },
        // The parser's own words belong under Details.
        Err(TemplateError::Damaged(details)) => TemplateFile::Refused {
            message:
                "The template file is damaged, so a part of it may be missing. Ask for it again."
                    .into(),
            details: Some(details),
        },
        Err(error) => TemplateFile::Refused {
            message: error.to_string(),
            details: None,
        },
    }
}

#[tauri::command]
fn open_template_file(path: String) -> TemplateFile {
    open_file(Path::new(&path))
}

/// Only a whole template is written, whatever the window asks for.
#[tauri::command]
fn write_template_file(path: String, file: String) -> Result<(), BridgeFailure> {
    read(&file)?;
    std::fs::write(&path, file)
        .map_err(|error| BridgeFailure::from(format!("Could not write the file: {error}")))
}

#[tauri::command]
fn saved_templates() -> Result<Vec<SavedFile>, BridgeFailure> {
    let saved = open_workspace()
        .and_then(|w| w.saved_templates())
        .map_err(BridgeFailure::from)?;
    saved
        .into_iter()
        .filter(|saved| !saved.draft)
        .map(|saved| {
            Ok(SavedFile {
                file: saved.template.write()?,
                id: saved.id,
            })
        })
        .collect()
}

#[tauri::command]
fn template_from(
    source: TemplateOf,
    name: String,
    audience: Option<String>,
    author: String,
    keep: Vec<String>,
) -> Result<TemplateBuilt, BridgeFailure> {
    let from = TemplateFrom {
        source: source.into(),
        name,
        audience,
        author,
    };
    let template = open_workspace()
        .and_then(|w| w.template_from(&from))
        .map_err(BridgeFailure::from)?;
    let refused = |error: TemplateError| BridgeFailure::from(error.to_string());
    let found = template.private_texts().map_err(refused)?;
    let keep: BTreeSet<String> = keep.into_iter().collect();
    let file = template.without_private(&keep).map_err(refused)?.write()?;
    Ok(TemplateBuilt { file, found })
}

#[tauri::command]
fn keep_template(file: String) -> Result<String, BridgeFailure> {
    let template = read(&file)?;
    open_workspace()
        .and_then(|mut w| w.keep_template(&template))
        .map(|saved| saved.id)
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn delete_saved_template(id: String) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.delete_saved_template(&id))
        .map_err(BridgeFailure::from)
}

command_family![
    template_library,
    preview_template: blocking,
    use_template: blocking,
    undo_template: blocking,
    open_template_file: blocking,
    write_template_file: blocking,
    saved_templates: blocking,
    template_from: blocking,
    keep_template: blocking,
    delete_saved_template: blocking,
];

#[cfg(test)]
mod tests {
    use super::*;

    fn opened(text: &str) -> std::io::Result<TemplateFile> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("a.ticketd.json");
        std::fs::write(&path, text)?;
        Ok(open_file(&path))
    }

    #[test]
    fn a_newer_and_a_damaged_file_each_say_their_own_words() -> std::io::Result<()> {
        assert!(matches!(
            opened(r#"{"ticketd":"template","format":2}"#)?,
            TemplateFile::Newer { message } if message.contains("needs a newer ticketd")
        ));
        assert!(matches!(
            opened(r#"{"ticketd":"template","#)?,
            TemplateFile::Refused { message, details: Some(_) }
                if message.contains("damaged") && !message.contains("line")
        ));
        assert!(matches!(
            opened(r#"{"ticketd":"other"}"#)?,
            TemplateFile::Refused { details: None, .. }
        ));
        Ok(())
    }

    #[test]
    fn a_file_that_is_no_template_is_not_written() -> std::io::Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("a.ticketd.json");
        let written = write_template_file(path.to_string_lossy().into_owned(), "{}".into());
        assert!(written.is_err() && !path.exists());
        Ok(())
    }
}
