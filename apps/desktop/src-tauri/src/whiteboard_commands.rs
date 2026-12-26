use crate::{BridgeFailure, open_workspace};
use ticketd_core::{Board, ChatSharedNotes, Note, WriteRequest, WriteResult};

#[tauri::command]
fn list_boards() -> Result<Vec<Board>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.boards())
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn board_notes(board_id: String) -> Result<Vec<Note>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.board_notes(&board_id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn show_note(id: String) -> Result<Note, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.note(&id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn chat_shared_notes(chat_id: String) -> Result<Vec<ChatSharedNotes>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.chat_shared_notes(&chat_id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn create_note(body: String, request_id: String) -> Result<Note, BridgeFailure> {
    match open_workspace()
        .and_then(|mut w| w.write(Some(&request_id), WriteRequest::CreateNote { body }))
        .map_err(BridgeFailure::from)?
    {
        WriteResult::Note(note) => Ok(note),
        _ => Err("Unexpected note creation result".into()),
    }
}

#[tauri::command]
fn set_note_withdrawn(
    id: String,
    withdrawn: bool,
    request_id: String,
) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            w.write(
                Some(&request_id),
                WriteRequest::SetNoteWithdrawn { id, withdrawn },
            )
        })
        .map(drop)
        .map_err(BridgeFailure::from)
}

command_family![
    list_boards: blocking,
    board_notes: blocking,
    show_note: blocking,
    chat_shared_notes: blocking,
    create_note: blocking,
    set_note_withdrawn: blocking,
];
