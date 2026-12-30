//! `ticketd board`: Whiteboards from the command line. Every change is a board
//! operation the core applies, one or many in one write.

use clap::{Args, Subcommand};
use serde::Serialize;
use ticketd_core::{
    BoardMatch, BoardOperation, BoardOperationResult, Error, Group, Note, NoteMatch,
    WhiteboardMatches, Workspace, WriteRequest, WriteResult,
};

type Failure = Box<dyn std::error::Error>;

/// The note text one page of a board holds, and the most of any one note.
const PAGE_TEXT: usize = 12_000;
const NOTE_TEXT: usize = 4_000;

const BATCH_HELP: &str = "A JSON array of up to 100 operations, saved all or none. \
`$name` refers to what an earlier operation with that `name` made.\n  \
{\"operation\":\"create_board\",\"name\":\"b\",\"title\":\"...\"}\n  \
{\"operation\":\"rename_board\",\"board\":ID,\"title\":\"...\"}\n  \
{\"operation\":\"add\",\"name\":\"a\",\"board\":\"$b\",\"body\":\"...\"}   optional: x and y (both, else free space), width, color, tags\n  \
{\"operation\":\"change\",\"note\":ID,\"body\":\"...\",\"was\":\"...\"}   optional: x, y, width, color, group (\"\" takes it out)\n  \
{\"operation\":\"tag\",\"notes\":[ID],\"add\":[\"...\"],\"remove\":[\"...\"]}\n  \
{\"operation\":\"group\",\"name\":\"g\",\"notes\":[ID],\"title\":\"...\"}\n  \
{\"operation\":\"rename_group\",\"board\":ID,\"group\":ID,\"title\":\"...\"}\n  \
{\"operation\":\"connect\",\"from\":ID,\"to\":ID}   also \"disconnect\"\n  \
{\"operation\":\"move\",\"notes\":[ID],\"board\":ID}   to another board, into free space\n  \
{\"operation\":\"trash\",\"notes\":[ID]}   also \"restore\"";

#[derive(Args)]
pub struct Write {
    /// The agent making this change; omit for the person
    #[arg(long)]
    agent: Option<String>,
    /// Makes retries safe: repeating this ID with the same input returns the first result instead of writing again
    #[arg(long)]
    pub request_id: Option<String>,
}

#[derive(Args)]
pub struct Page {
    /// Return at most this many results (1-200)
    #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(1..=200))]
    limit: u32,
    /// Skip this many results (for paging)
    #[arg(long, default_value_t = 0)]
    offset: u32,
}

#[derive(Args)]
pub struct Looks {
    /// Canvas position; give --x and --y together
    #[arg(long, allow_hyphen_values = true)]
    x: Option<i64>,
    #[arg(long, allow_hyphen_values = true)]
    y: Option<i64>,
    /// Width in canvas pixels, 160 to 560
    #[arg(long)]
    width: Option<i64>,
    /// red, orange, yellow, green, teal or purple; an empty value removes it
    #[arg(long)]
    color: Option<String>,
}

#[derive(Subcommand)]
pub enum BoardCommand {
    /// List boards, Scratchpad first
    List {
        #[command(flatten)]
        page: Page,
    },
    /// Read a page of a board: its notes, positions, groups, connectors and tags
    Read {
        /// The board ID (see `board list`)
        board: String,
        /// Only notes with this tag (repeatable)
        #[arg(long)]
        tag: Vec<String>,
        #[command(flatten)]
        page: Page,
    },
    /// Show one note with its whole text
    Note { id: String },
    /// Find boards by name and notes by their words or tags, across every board
    Search {
        /// Text to search for; omit to search by tag alone
        query: Option<String>,
        /// Only notes with this tag (repeatable)
        #[arg(long, required_unless_present = "query")]
        tag: Vec<String>,
        #[command(flatten)]
        page: Page,
    },
    /// Move notes of one board to another; each takes free space there
    Move {
        #[arg(required = true)]
        notes: Vec<String>,
        /// The board ID to move them to
        #[arg(long)]
        to: String,
        #[command(flatten)]
        write: Write,
    },
    /// Create a named board
    Create {
        title: String,
        #[command(flatten)]
        write: Write,
    },
    /// Rename a named board
    Rename {
        /// The board ID (see `board list`)
        board: String,
        title: String,
        #[command(flatten)]
        write: Write,
    },
    /// Put a note on a board; without --x and --y it takes free space
    Add {
        /// The board ID (see `board list`)
        board: String,
        /// The note's Markdown
        #[arg(long, conflicts_with = "body_file", allow_hyphen_values = true)]
        body: Option<String>,
        /// Read the Markdown from a file (- reads stdin)
        #[arg(long, required_unless_present = "body")]
        body_file: Option<String>,
        /// A tag (repeatable)
        #[arg(long)]
        tag: Vec<String>,
        #[command(flatten)]
        looks: Looks,
        #[command(flatten)]
        write: Write,
    },
    /// Change a note's text, place, width or color (supply only what changes)
    Change {
        /// The note ID (see `board read`)
        note: String,
        /// Replace the Markdown
        #[arg(long, conflicts_with = "body_file", allow_hyphen_values = true)]
        body: Option<String>,
        /// Replace the Markdown with a file's contents (- reads stdin)
        #[arg(long)]
        body_file: Option<String>,
        /// The text the edit was based on; required from an agent. If the note says
        /// otherwise now, an agent's text goes beside it and a person's is refused
        #[arg(long, conflicts_with = "was_file", allow_hyphen_values = true)]
        was: Option<String>,
        /// Read --was from a file
        #[arg(long)]
        was_file: Option<String>,
        #[command(flatten)]
        looks: Looks,
        #[command(flatten)]
        write: Write,
    },
    /// Put a tag on notes (or take it off with --remove)
    Tag {
        tag: String,
        #[arg(required = true)]
        notes: Vec<String>,
        #[arg(long)]
        remove: bool,
        #[command(flatten)]
        write: Write,
    },
    /// Put notes of one board into a new group
    Group {
        #[arg(required = true)]
        notes: Vec<String>,
        /// The group's name
        #[arg(long)]
        title: Option<String>,
        #[command(flatten)]
        write: Write,
    },
    /// Take notes out of their groups
    Ungroup {
        #[arg(required = true)]
        notes: Vec<String>,
        #[command(flatten)]
        write: Write,
    },
    /// Rename a group
    RenameGroup {
        /// The board ID
        board: String,
        /// The group ID (see `board read`)
        group: String,
        title: String,
        #[command(flatten)]
        write: Write,
    },
    /// Connect one note to another on its board (or disconnect with --remove)
    Connect {
        from: String,
        to: String,
        #[arg(long)]
        remove: bool,
        #[command(flatten)]
        write: Write,
    },
    /// Move notes to Trash
    Trash {
        #[arg(required = true)]
        notes: Vec<String>,
        #[command(flatten)]
        write: Write,
    },
    /// Restore notes from Trash to their places
    Restore {
        #[arg(required = true)]
        notes: Vec<String>,
        #[command(flatten)]
        write: Write,
    },
    /// List boards and notes in Trash
    TrashList {
        #[command(flatten)]
        page: Page,
    },
    /// Apply several operations in one write (JSON file, - reads stdin)
    #[command(after_help = BATCH_HELP)]
    Batch {
        /// The JSON file of operations (- reads stdin)
        file: String,
        #[command(flatten)]
        write: Write,
    },
}

impl BoardCommand {
    pub fn request_id(&self) -> Option<&str> {
        match self {
            Self::Create { write, .. }
            | Self::Rename { write, .. }
            | Self::Add { write, .. }
            | Self::Change { write, .. }
            | Self::Tag { write, .. }
            | Self::Move { write, .. }
            | Self::Group { write, .. }
            | Self::Ungroup { write, .. }
            | Self::RenameGroup { write, .. }
            | Self::Connect { write, .. }
            | Self::Trash { write, .. }
            | Self::Restore { write, .. }
            | Self::Batch { write, .. } => write.request_id.as_deref(),
            Self::List { .. }
            | Self::Read { .. }
            | Self::Note { .. }
            | Self::Search { .. }
            | Self::TrashList { .. } => None,
        }
    }
}

#[derive(Serialize)]
struct BoardRow {
    id: String,
    name: String,
    notes: i64,
    changed_at: String,
}

/// A note as a page of its board shows it: nothing empty is spelled out.
#[derive(Serialize)]
struct NoteRow {
    id: String,
    x: i64,
    y: i64,
    width: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    group: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    connects: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    author: Option<String>,
    body: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    body_truncated: bool,
}

#[derive(Serialize)]
struct BoardPage {
    board: ticketd_core::Board,
    groups: Vec<Group>,
    notes: Vec<NoteRow>,
    total: usize,
    offset: usize,
    next_offset: Option<usize>,
    truncated: bool,
    /// How to get what this page left out.
    fetch: Vec<String>,
}

#[derive(Serialize)]
struct TrashRow {
    board_id: String,
    board: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    note_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    notes: Option<i64>,
    trashed_at: String,
}

fn page<T>(items: Vec<T>, page: &Page) -> Vec<T> {
    items
        .into_iter()
        .skip(page.offset as usize)
        .take(page.limit as usize)
        .collect()
}

/// One page of rows, and what it left out.
#[derive(Serialize)]
struct Listed<T> {
    #[serde(flatten)]
    rows: T,
    total: usize,
    offset: usize,
    next_offset: Option<usize>,
    truncated: bool,
    fetch: Vec<String>,
}

#[derive(Serialize)]
struct BoardRows {
    boards: Vec<BoardRow>,
}

#[derive(Serialize)]
struct TrashRows {
    items: Vec<TrashRow>,
}

fn listed<T, R>(
    items: Vec<T>,
    shown: &Page,
    command: &str,
    rows: impl FnOnce(Vec<T>) -> R,
) -> Listed<R> {
    let total = items.len();
    let offset = shown.offset as usize;
    let end = offset + shown.limit as usize;
    let next_offset = (end < total).then_some(end);
    Listed {
        rows: rows(page(items, shown)),
        total,
        offset,
        next_offset,
        truncated: next_offset.is_some(),
        fetch: next_offset
            .map(|next| {
                format!(
                    "ticketd board {command} --offset {next} --limit {}",
                    shown.limit
                )
            })
            .into_iter()
            .collect(),
    }
}

fn list(workspace: &Workspace, shown: &Page) -> Result<String, Error> {
    let (total, boards) = workspace.read(|workspace| {
        let all = workspace.boards()?;
        let total = all.len();
        let slice = page(all, shown);
        let ids: Vec<&str> = slice.iter().map(|board| board.id.as_str()).collect();
        let mut activities = workspace.board_activities(&ids)?;
        let boards = slice
            .into_iter()
            .map(|board| {
                let (notes, changed_at) =
                    activities.remove(&board.id).map_or((0, None), |(c, t)| {
                        (i64::try_from(c).unwrap_or(i64::MAX), t)
                    });
                BoardRow {
                    id: board.id,
                    name: board.name,
                    notes,
                    changed_at: changed_at.unwrap_or(board.created_at),
                }
            })
            .collect::<Vec<_>>();
        Ok((total, boards))
    })?;
    let offset = shown.offset as usize;
    let end = offset + shown.limit as usize;
    let next_offset = (end < total).then_some(end);
    let rows = Listed {
        rows: BoardRows { boards },
        total,
        offset,
        next_offset,
        truncated: next_offset.is_some(),
        fetch: next_offset
            .map(|next| format!("ticketd board list --offset {next} --limit {}", shown.limit))
            .into_iter()
            .collect(),
    };
    Ok(serde_json::to_string(&rows)?)
}

/// Matches the way a page of a board does: what it holds, and what it left out.
#[derive(Serialize)]
struct SearchPage {
    boards: Vec<BoardMatch>,
    notes: Vec<NoteMatch>,
    total_boards: usize,
    total_notes: usize,
    offset: usize,
    next_offset: Option<usize>,
    truncated: bool,
    fetch: Vec<String>,
}

fn normalized(tags: &[String]) -> Vec<String> {
    tags.iter().map(|tag| tag.trim().to_lowercase()).collect()
}

fn filters(tags: &[String]) -> String {
    tags.iter().map(|tag| format!(" --tag {tag:?}")).collect()
}

fn search(
    workspace: &Workspace,
    query: Option<&str>,
    tags: &[String],
    shown: &Page,
) -> Result<String, Failure> {
    let tags = normalized(tags);
    let found = match query {
        Some(query) => {
            let mut found = workspace.search_whiteboards(query)?;
            found
                .notes
                .retain(|note| tags.iter().all(|tag| note.tags.contains(tag)));
            // A tag filter is about notes.
            if !tags.is_empty() {
                found.boards.clear();
            }
            found
        }
        None => WhiteboardMatches {
            boards: Vec::new(),
            notes: workspace
                .tagged_notes(&tags)?
                .into_iter()
                .map(|found| NoteMatch {
                    line: found
                        .note
                        .body
                        .lines()
                        .find(|line| !line.trim().is_empty())
                        .unwrap_or_default()
                        .chars()
                        .take(300)
                        .collect(),
                    id: found.note.id,
                    board_id: found.note.board_id,
                    board: found.board,
                    changed_at: found.changed_at,
                    tags: found.note.tags,
                })
                .collect(),
        },
    };
    let (total_boards, total_notes) = (found.boards.len(), found.notes.len());
    let offset = shown.offset as usize;
    let end = offset + shown.limit as usize;
    let next_offset = (end < total_boards.max(total_notes)).then_some(end);
    let fetch = next_offset
        .map(|next| {
            let words = query.map_or_else(String::new, |query| format!(" {query:?}"));
            format!(
                "ticketd board search{words}{} --offset {next} --limit {}",
                filters(&tags),
                shown.limit
            )
        })
        .into_iter()
        .collect();
    Ok(serde_json::to_string(&SearchPage {
        boards: page(found.boards, shown),
        notes: page(found.notes, shown),
        total_boards,
        total_notes,
        offset,
        next_offset,
        truncated: next_offset.is_some(),
        fetch,
    })?)
}

fn read(
    workspace: &Workspace,
    board_id: &str,
    tags: &[String],
    shown: &Page,
) -> Result<String, Failure> {
    let (board, mut notes, groups) = workspace.read(|workspace| {
        let board = workspace
            .boards()?
            .into_iter()
            .find(|board| board.id == board_id)
            .ok_or_else(|| Error::BoardNotFound(board_id.to_owned()))?;
        Ok((
            board,
            workspace.board_notes(board_id)?,
            workspace.board_groups(board_id)?,
        ))
    })?;
    let tags = normalized(tags);
    notes.retain(|note| tags.iter().all(|tag| note.tags.contains(tag)));
    let total = notes.len();
    let offset = shown.offset as usize;
    let mut rows: Vec<NoteRow> = Vec::new();
    let mut room = PAGE_TEXT;
    let mut fetch = Vec::new();
    for note in notes.into_iter().skip(offset).take(shown.limit as usize) {
        let length = note.body.chars().count();
        let kept = length.min(NOTE_TEXT);
        if kept > room && !rows.is_empty() {
            break;
        }
        room = room.saturating_sub(kept);
        if kept < length {
            fetch.push(format!("ticketd board note {}", note.id));
        }
        rows.push(row(note, kept < length));
    }
    let next = offset + rows.len();
    let next_offset = (next < total).then_some(next);
    if let Some(next) = next_offset {
        fetch.push(format!(
            "ticketd board read {board_id}{} --offset {next} --limit {}",
            filters(&tags),
            shown.limit
        ));
    }
    Ok(serde_json::to_string(&BoardPage {
        board,
        groups,
        truncated: !fetch.is_empty(),
        notes: rows,
        total,
        offset,
        next_offset,
        fetch,
    })?)
}

fn row(note: Note, truncated: bool) -> NoteRow {
    let body = if truncated {
        note.body.chars().take(NOTE_TEXT).collect()
    } else {
        note.body
    };
    NoteRow {
        id: note.id,
        x: note.x,
        y: note.y,
        width: note.width,
        color: note.color,
        tags: note.tags,
        group: note.group,
        connects: note.connects,
        author: note.author,
        body,
        body_truncated: truncated,
    }
}

fn trash_list(workspace: &Workspace, shown: &Page) -> Result<String, Failure> {
    let rows = workspace
        .whiteboard_trash()?
        .into_iter()
        .map(|item| TrashRow {
            board_id: item.board.id,
            board: item.board.name,
            notes: item.note.is_none().then_some(item.count),
            note_id: item.note.as_ref().map(|note| note.id.clone()),
            text: item.note.map(|note| note.body.chars().take(200).collect()),
            trashed_at: item.trashed_at,
        })
        .collect();
    let rows = listed(rows, shown, "trash-list", |items| TrashRows { items });
    Ok(serde_json::to_string(&rows)?)
}

fn apply(
    workspace: &mut Workspace,
    write: Write,
    operations: Vec<BoardOperation>,
) -> Result<Vec<BoardOperationResult>, Error> {
    match super::retry::write(
        workspace,
        write.request_id.as_deref(),
        WriteRequest::BoardBatch {
            operations,
            agent: write.agent,
        },
    )? {
        WriteResult::BoardBatch(results) => Ok(results),
        _ => Err(Error::InvalidBatch("unexpected result".into())),
    }
}

/// A command that is one change prints that change and reports its error plainly.
fn single(
    workspace: &mut Workspace,
    write: Write,
    operations: Vec<BoardOperation>,
) -> Result<String, Failure> {
    let results = apply(workspace, write, operations).map_err(|error| match error {
        Error::BatchOperation { source, .. } => *source,
        other => other,
    })?;
    // Several operations of one command (ungroup) print as one.
    let mut all = BoardOperationResult::default();
    for result in results {
        all.board = result.board.or(all.board);
        all.group = result.group.or(all.group);
        all.notice = result.notice.or(all.notice);
        all.notes.extend(result.notes);
    }
    Ok(serde_json::to_string(&all)?)
}

/// Parse a batch one operation at a time so a malformed one is named by its index.
fn parse(text: &str) -> Result<Vec<BoardOperation>, Failure> {
    let values: Vec<serde_json::Value> = serde_json::from_str(text)
        .map_err(|error| format!("a batch is a JSON array of operations: {error}"))?;
    values
        .into_iter()
        .enumerate()
        .map(|(index, value)| {
            serde_json::from_value(value)
                .map_err(|error| format!("batch operation {index}: {error}").into())
        })
        .collect()
}

pub fn run(workspace: &mut Workspace, command: BoardCommand) -> Result<String, Failure> {
    let read_file = super::read_file_or_stdin;
    match command {
        BoardCommand::List { page } => Ok(list(workspace, &page)?),
        BoardCommand::Read { board, tag, page } => read(workspace, &board, &tag, &page),
        BoardCommand::Note { id } => Ok(serde_json::to_string(&workspace.show_note(&id)?)?),
        BoardCommand::TrashList { page } => trash_list(workspace, &page),
        BoardCommand::Search { query, tag, page } => {
            search(workspace, query.as_deref(), &tag, &page)
        }
        BoardCommand::Move { notes, to, write } => single(
            workspace,
            write,
            vec![BoardOperation::Move { notes, board: to }],
        ),
        BoardCommand::Create { title, write } => single(
            workspace,
            write,
            vec![BoardOperation::CreateBoard { name: None, title }],
        ),
        BoardCommand::Rename {
            board,
            title,
            write,
        } => single(
            workspace,
            write,
            vec![BoardOperation::RenameBoard { board, title }],
        ),
        BoardCommand::Add {
            board,
            body,
            body_file,
            tag,
            looks,
            write,
        } => single(
            workspace,
            write,
            vec![BoardOperation::Add {
                name: None,
                board,
                body: super::read_content(body, body_file)?.unwrap_or_default(),
                x: looks.x,
                y: looks.y,
                width: looks.width,
                color: looks.color,
                tags: tag,
            }],
        ),
        BoardCommand::Change {
            note,
            body,
            body_file,
            was,
            was_file,
            looks,
            write,
        } => {
            let body = super::read_content(body, body_file)?;
            let was = match was_file {
                Some(file) => Some(read_file(&file)?),
                None => was,
            };
            if body.is_none()
                && looks.x.is_none()
                && looks.y.is_none()
                && looks.width.is_none()
                && looks.color.is_none()
            {
                return Err("provide --body, --body-file, --x, --y, --width or --color".into());
            }
            single(
                workspace,
                write,
                vec![BoardOperation::Change {
                    note,
                    body,
                    was,
                    x: looks.x,
                    y: looks.y,
                    width: looks.width,
                    color: looks.color,
                    group: None,
                }],
            )
        }
        BoardCommand::Tag {
            tag,
            notes,
            remove,
            write,
        } => {
            let (add, remove) = if remove {
                (Vec::new(), vec![tag])
            } else {
                (vec![tag], Vec::new())
            };
            single(
                workspace,
                write,
                vec![BoardOperation::Tag { notes, add, remove }],
            )
        }
        BoardCommand::Group {
            notes,
            title,
            write,
        } => single(
            workspace,
            write,
            vec![BoardOperation::Group {
                name: None,
                notes,
                title,
            }],
        ),
        BoardCommand::Ungroup { notes, write } => single(
            workspace,
            write,
            notes
                .into_iter()
                .map(|note| BoardOperation::Change {
                    note,
                    body: None,
                    was: None,
                    x: None,
                    y: None,
                    width: None,
                    color: None,
                    group: Some(String::new()),
                })
                .collect(),
        ),
        BoardCommand::RenameGroup {
            board,
            group,
            title,
            write,
        } => single(
            workspace,
            write,
            vec![BoardOperation::RenameGroup {
                board,
                group,
                title,
            }],
        ),
        BoardCommand::Connect {
            from,
            to,
            remove,
            write,
        } => single(
            workspace,
            write,
            vec![if remove {
                BoardOperation::Disconnect { from, to }
            } else {
                BoardOperation::Connect { from, to }
            }],
        ),
        BoardCommand::Trash { notes, write } => {
            single(workspace, write, vec![BoardOperation::Trash { notes }])
        }
        BoardCommand::Restore { notes, write } => {
            single(workspace, write, vec![BoardOperation::Restore { notes }])
        }
        BoardCommand::Batch { file, write } => {
            let operations = parse(&read_file(&file)?)?;
            Ok(serde_json::to_string(&apply(
                workspace, write, operations,
            )?)?)
        }
    }
}
