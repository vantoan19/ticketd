use crate::{BridgeFailure, open_workspace};
use ticketd_core::{
    Board, BoardPreview, ChatSharedNotes, Group, MoveTarget, NewNote, Note, NoteChange, NoteLink,
    NoteMove, NoteTagChoice, TaggedNote, Trashed, WhiteboardMatches, WriteRequest, WriteResult,
};

#[tauri::command]
fn search_whiteboards(query: String) -> Result<WhiteboardMatches, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.search_whiteboards(&query))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn move_notes(
    ids: Vec<String>,
    target: MoveTarget,
    request_id: String,
) -> Result<NoteMove, BridgeFailure> {
    match write(&request_id, WriteRequest::MoveNotes { ids, target })? {
        WriteResult::NotesMoved(moved) => Ok(moved),
        _ => Err("Unexpected note move result".into()),
    }
}

#[tauri::command]
fn set_note_move(moved: NoteMove, undone: bool, request_id: String) -> Result<(), BridgeFailure> {
    write(&request_id, WriteRequest::SetNoteMove { moved, undone }).map(drop)
}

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
        .and_then(|w| w.show_note(&id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn note_chats(note_id: String) -> Result<Vec<String>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.note_chats(&note_id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn chat_shared_notes(chat_id: String) -> Result<Vec<ChatSharedNotes>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.chat_shared_notes(&chat_id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn set_note_withdrawn(
    id: String,
    withdrawn: bool,
    was: Option<String>,
    request_id: String,
) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            w.write(
                Some(&request_id),
                WriteRequest::SetNoteWithdrawn { id, withdrawn, was },
            )
        })
        .map(drop)
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn board_note_links(board_id: String) -> Result<Vec<NoteLink>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.board_note_links(&board_id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn set_note_link(
    note_id: String,
    record: String,
    linked: bool,
    request_id: String,
) -> Result<(), BridgeFailure> {
    let request = WriteRequest::SetNoteLink {
        note_id,
        record,
        linked,
    };
    write(&request_id, request).map(drop)
}

#[tauri::command]
fn list_board_previews() -> Result<Vec<BoardPreview>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.board_previews())
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn list_note_tags() -> Result<Vec<NoteTagChoice>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.note_tag_choices())
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn tagged_notes(tags: Vec<String>) -> Result<Vec<TaggedNote>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.tagged_notes(&tags))
        .map_err(BridgeFailure::from)
}

/// Every change to boards and notes goes through the retry-safe write seam.
fn write(request_id: &str, request: WriteRequest) -> Result<WriteResult, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.write(Some(request_id), request))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn create_board(name: String, request_id: String) -> Result<Board, BridgeFailure> {
    match write(&request_id, WriteRequest::CreateBoard { name })? {
        WriteResult::Board(board) => Ok(board),
        _ => Err("Unexpected board creation result".into()),
    }
}

#[tauri::command]
fn rename_board(id: String, name: String, request_id: String) -> Result<(), BridgeFailure> {
    write(&request_id, WriteRequest::RenameBoard { id, name }).map(drop)
}

#[tauri::command]
fn add_note(board_id: String, note: NewNote, request_id: String) -> Result<Note, BridgeFailure> {
    match write(&request_id, WriteRequest::AddNote { board_id, note })? {
        WriteResult::Note(note) => Ok(note),
        _ => Err("Unexpected note creation result".into()),
    }
}

#[tauri::command]
fn change_notes(changes: Vec<NoteChange>, request_id: String) -> Result<Vec<Note>, BridgeFailure> {
    match write(&request_id, WriteRequest::ChangeNotes { changes })? {
        WriteResult::Notes(notes) => Ok(notes),
        _ => Err("Unexpected note change result".into()),
    }
}

#[tauri::command]
fn duplicate_notes(ids: Vec<String>, request_id: String) -> Result<Vec<Note>, BridgeFailure> {
    match write(&request_id, WriteRequest::DuplicateNotes { ids })? {
        WriteResult::Notes(notes) => Ok(notes),
        _ => Err("Unexpected note copy result".into()),
    }
}

#[tauri::command]
fn tag_notes(
    ids: Vec<String>,
    tag: String,
    present: bool,
    restore: bool,
    request_id: String,
) -> Result<Vec<Note>, BridgeFailure> {
    let request = WriteRequest::TagNotes {
        ids,
        tag,
        present,
        restore,
    };
    match write(&request_id, request)? {
        WriteResult::Notes(notes) => Ok(notes),
        _ => Err("Unexpected note tag result".into()),
    }
}

#[tauri::command]
fn whiteboard_trash() -> Result<Vec<Trashed>, BridgeFailure> {
    Ok(open_workspace()?.whiteboard_trash()?)
}

#[tauri::command]
fn board_groups(board_id: String) -> Result<Vec<Group>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.board_groups(&board_id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn set_notes_trashed(
    ids: Vec<String>,
    trashed: bool,
    request_id: String,
) -> Result<(), BridgeFailure> {
    write(&request_id, WriteRequest::SetNotesTrashed { ids, trashed }).map(drop)
}

#[tauri::command]
fn set_board_trashed(id: String, trashed: bool, request_id: String) -> Result<(), BridgeFailure> {
    write(&request_id, WriteRequest::SetBoardTrashed { id, trashed }).map(drop)
}

#[tauri::command]
fn group_notes(ids: Vec<String>, request_id: String) -> Result<Group, BridgeFailure> {
    match write(&request_id, WriteRequest::GroupNotes { ids })? {
        WriteResult::Group(group) => Ok(group),
        _ => Err("Unexpected group creation result".into()),
    }
}

#[tauri::command]
fn rename_group(
    board_id: String,
    id: String,
    name: String,
    request_id: String,
) -> Result<(), BridgeFailure> {
    write(
        &request_id,
        WriteRequest::RenameGroup { board_id, id, name },
    )
    .map(drop)
}

#[tauri::command]
fn connect_notes(
    from: String,
    to: String,
    connected: bool,
    request_id: String,
) -> Result<(), BridgeFailure> {
    write(
        &request_id,
        WriteRequest::ConnectNotes {
            from,
            to,
            connected,
        },
    )
    .map(drop)
}

command_family![
    whiteboard_trash: blocking,
    set_notes_trashed: blocking,
    set_board_trashed: blocking,
    list_boards: blocking,
    board_notes: blocking,
    show_note: blocking,
    chat_shared_notes: blocking,
    note_chats: blocking,
    board_note_links: blocking,
    set_note_link: blocking,
    set_note_withdrawn: blocking,
    list_board_previews: blocking,
    create_board: blocking,
    rename_board: blocking,
    add_note: blocking,
    change_notes: blocking,
    duplicate_notes: blocking,
    list_note_tags: blocking,
    tagged_notes: blocking,
    tag_notes: blocking,
    board_groups: blocking,
    group_notes: blocking,
    rename_group: blocking,
    connect_notes: blocking,
    search_whiteboards: blocking,
    move_notes: blocking,
    set_note_move: blocking,
];
