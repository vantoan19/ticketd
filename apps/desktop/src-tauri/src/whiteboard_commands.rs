use crate::{BridgeFailure, open_workspace};
use ticketd_core::{Board, Note};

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

command_family![list_boards: blocking, board_notes: blocking];
