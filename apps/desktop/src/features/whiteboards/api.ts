import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import type { BridgeCommand } from "@/lib/api/bridge-commands";
import { lazySchema } from "@/lib/api/lazy-schema";
import { read } from "@/lib/workspace-reads";

const boardSchema = lazySchema(() =>
  z.object({ id: z.string(), name: z.string(), created_at: z.string() }),
);
export const noteSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    board_id: z.string(),
    body: z.string(),
    x: z.number(),
    y: z.number(),
    width: z.number(),
    color: z.string().nullable(),
    created_at: z.string(),
    tags: z.array(z.string()).optional(),
    /** The group of its board it is in. */
    group: z.string().nullish(),
    /** The notes on its board it points at. */
    connects: z.array(z.string()).optional(),
    author: z.string().nullish(),
    chat_id: z.string().nullish(),
  }),
);
const groupSchema = lazySchema(() =>
  z.object({ id: z.string(), name: z.string() }),
);
const previewSchema = lazySchema(() =>
  z.object({
    board: boardSchema,
    count: z.number(),
    changed_at: z.string(),
    left: z.number(),
    top: z.number(),
    width: z.number(),
    notes: z.array(
      z.object({
        id: z.string(),
        x: z.number(),
        y: z.number(),
        width: z.number(),
        color: z.string().nullable(),
        tags: z.array(z.string()).optional(),
        text: z.string(),
        picture: z.string().nullable(),
        group: z.string().nullish(),
        connects: z.array(z.string()).optional(),
      }),
    ),
  }),
);

const matchesSchema = lazySchema(() =>
  z.object({
    boards: z.array(
      z.object({
        id: z.string(),
        name: z.string(),
        count: z.number(),
        changed_at: z.string(),
      }),
    ),
    notes: z.array(
      z.object({
        id: z.string(),
        board_id: z.string(),
        board: z.string(),
        line: z.string(),
        changed_at: z.string(),
        tags: z.array(z.string()),
      }),
    ),
  }),
);
const placeSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    board_id: z.string(),
    x: z.number(),
    y: z.number(),
    group: z.string().nullable(),
  }),
);
const moveSchema = lazySchema(() =>
  z.object({
    board_id: z.string(),
    board_name: z.string(),
    created: z.boolean(),
    before: z.array(placeSchema),
    after: z.array(placeSchema),
    cut: z.array(z.object({ from: z.string(), to: z.string() })),
  }),
);

export type NoteMove = z.infer<typeof moveSchema>;
export type MoveTarget =
  { kind: "board"; id: string } | { kind: "new"; name: string };
const trashedSchema = lazySchema(() =>
  z.object({
    board: boardSchema,
    note: noteSchema.nullable(),
    count: z.number(),
    trashed_at: z.string(),
  }),
);

export type Group = z.infer<typeof groupSchema>;
export type Board = z.infer<typeof boardSchema>;
/** A board in Trash, or a note there whose board is not. */
export type Trashed = z.infer<typeof trashedSchema>;
export type Note = z.infer<typeof noteSchema>;
export type BoardPreview = z.infer<typeof previewSchema>;
export type PreviewNote = BoardPreview["notes"][number];
/** What changes on one note; an absent field stays. */
export type NoteChange = {
  id: string;
  body?: string;
  /** The text the change was made from: refused when the note says otherwise. */
  was?: string;
  x?: number;
  y?: number;
  width?: number;
  /** A tag tint's name, or empty for none. */
  color?: string;
  /** A group of its board to be in, or empty for none. */
  group?: string;
  /** Who the text is by, as it was: Undo and Restore give its name back. */
  mark?: { author: string | null; chat_id: string | null };
  /** If an agent rewrote the note meanwhile, this text stays and theirs goes beside. */
  keep_mine?: boolean;
};
/** Where a new note goes: where the person put it, or the next free place. */
export type Place =
  | { kind: "at"; x: number; y: number }
  | { kind: "free"; after: string | null; view_width: number | null };

/** Whiteboards' Trash, where a board's ID would stand. */
export const TRASH = "trash";

/** The permanent board every Workspace has; the core seeds it with this id. */
/** Quick Capture saved a note; `detail` is its ID. */
export const NOTE_CAPTURED = "ticketd:note-captured";

export const SCRATCHPAD_BOARD_ID = "6b0b1d5e-93a4-4b5f-9a0e-2f4f3f0c7a11";

export const boardsRead = read({
  key: "boards",
  call: async () => z.array(boardSchema).parse(await invoke("list_boards")),
  failure: "load Whiteboards",
});

export const boardPreviewsRead = read({
  key: "board-previews",
  call: async () =>
    z.array(previewSchema).parse(await invoke("list_board_previews")),
  failure: "load boards",
});

export const trashRead = read({
  key: "whiteboard-trash",
  call: async () =>
    z.array(trashedSchema).parse(await invoke("whiteboard_trash")),
  failure: "load Trash",
});

export const boardNotesRead = read({
  key: "board-notes",
  call: async (boardId: string) =>
    z.array(noteSchema).parse(await invoke("board_notes", { boardId })),
  failure: "load notes",
});

export const boardGroupsRead = read({
  key: "board-groups",
  call: async (boardId: string) =>
    z.array(groupSchema).parse(await invoke("board_groups", { boardId })),
  failure: "load groups",
});

/** A write the core saves once, however often the request is repeated. */
const write = (command: BridgeCommand, args: Record<string, unknown>) =>
  invoke(command, { ...args, requestId: crypto.randomUUID() });

export const whiteboardApi = {
  note: async (id: string) =>
    noteSchema.parse(await invoke("show_note", { id })),
  add: async (
    boardId: string,
    body: string,
    place: Place,
    requestId: string = crypto.randomUUID(),
    tags: readonly string[] = [],
    from?: { author: string; chat_id: string },
    copyOf?: string,
  ) =>
    noteSchema.parse(
      await invoke("add_note", {
        boardId,
        note: {
          body,
          place,
          ...(tags.length > 0 && { tags }),
          ...(from && { from }),
          ...(copyOf && { copy_of: copyOf }),
        },
        requestId,
      }),
    ),
  change: async (changes: NoteChange[]) =>
    z.array(noteSchema).parse(await write("change_notes", { changes })),
  duplicate: async (ids: string[]) =>
    z.array(noteSchema).parse(await write("duplicate_notes", { ids })),
  /** Moves notes to another board, or to one the move makes. */
  move: async (ids: string[], target: MoveTarget) =>
    moveSchema.parse(await write("move_notes", { ids, target })),
  /** Takes a move back, or makes it again: Undo and Redo. */
  setMove: async (moved: NoteMove, undone: boolean) =>
    void (await write("set_note_move", { moved, undone })),
  /** The Chats on this computer a note went to or came from. */
  chats: async (noteId: string) =>
    z.array(z.string()).parse(await invoke("note_chats", { noteId })),
  /** Takes a note back off its board, or returns it: Undo and Redo. */
  setWithdrawn: async (id: string, withdrawn: boolean, was?: string) =>
    void (await write("set_note_withdrawn", {
      id,
      withdrawn,
      ...(was !== undefined && { was }),
    })),
  setNotesTrashed: async (ids: string[], trashed: boolean) =>
    void (await write("set_notes_trashed", { ids, trashed })),
  setBoardTrashed: async (id: string, trashed: boolean) =>
    void (await write("set_board_trashed", { id, trashed })),
  createBoard: async (name: string) =>
    boardSchema.parse(await write("create_board", { name })),
  renameBoard: async (id: string, name: string) =>
    void (await write("rename_board", { id, name })),
  group: async (ids: string[]) =>
    groupSchema.parse(await write("group_notes", { ids })),
  renameGroup: async (boardId: string, id: string, name: string) =>
    void (await write("rename_group", { boardId, id, name })),
  /** Draws the connector from one note to another, or takes it off. */
  connect: async (from: string, to: string, connected: boolean) =>
    void (await write("connect_notes", { from, to, connected })),
};

export const searchRead = read({
  key: "whiteboard-search",
  call: async (query: string) =>
    matchesSchema.parse(await invoke("search_whiteboards", { query })),
  failure: "search Whiteboards",
});

export const noteRead = read({
  key: "note",
  call: (id: string) => whiteboardApi.note(id),
  failure: "load the note",
});

export const noteChatsRead = read({
  key: "note-chats",
  call: (id: string) => whiteboardApi.chats(id),
  failure: "load the note's Chats",
});
