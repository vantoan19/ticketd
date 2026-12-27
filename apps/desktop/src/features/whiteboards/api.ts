import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import type { BridgeCommand } from "@/lib/api/bridge-commands";
import { lazySchema } from "@/lib/api/lazy-schema";
import { read } from "@/lib/workspace-reads";

const boardSchema = lazySchema(() =>
  z.object({ id: z.string(), name: z.string(), created_at: z.string() }),
);
const noteSchema = lazySchema(() =>
  z.object({
    id: z.string(),
    board_id: z.string(),
    body: z.string(),
    x: z.number(),
    y: z.number(),
    width: z.number(),
    color: z.string().nullable(),
    created_at: z.string(),
    author: z.string().nullish(),
    chat_id: z.string().nullish(),
  }),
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
        text: z.string(),
        picture: z.string().nullable(),
      }),
    ),
  }),
);

const trashedSchema = lazySchema(() =>
  z.object({
    board: boardSchema,
    note: noteSchema.nullable(),
    count: z.number(),
    trashed_at: z.string(),
  }),
);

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
};
/** Where a new note goes: where the person put it, or the next free place. */
export type Place =
  | { kind: "at"; x: number; y: number }
  | { kind: "free"; after: string | null; view_width: number | null };

/** Whiteboards' Trash, where a board's ID would stand. */
export const TRASH = "trash";

/** The permanent board every Workspace has; the core seeds it with this id. */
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
    from?: { author: string; chat_id: string },
  ) =>
    noteSchema.parse(
      await invoke("add_note", {
        boardId,
        note: { body, place, ...(from && { from }) },
        requestId,
      }),
    ),
  change: async (changes: NoteChange[]) =>
    z.array(noteSchema).parse(await write("change_notes", { changes })),
  duplicate: async (ids: string[]) =>
    z.array(noteSchema).parse(await write("duplicate_notes", { ids })),
  /** The Chats on this computer a note went to or came from. */
  chats: async (noteId: string) =>
    z.array(z.string()).parse(await invoke("note_chats", { noteId })),
  /** Takes a note back off its board, or returns it: Undo and Redo. */
  setWithdrawn: async (id: string, withdrawn: boolean) =>
    void (await write("set_note_withdrawn", { id, withdrawn })),
  setNotesTrashed: async (ids: string[], trashed: boolean) =>
    void (await write("set_notes_trashed", { ids, trashed })),
  setBoardTrashed: async (id: string, trashed: boolean) =>
    void (await write("set_board_trashed", { id, trashed })),
  createBoard: async (name: string) =>
    boardSchema.parse(await write("create_board", { name })),
  renameBoard: async (id: string, name: string) =>
    void (await write("rename_board", { id, name })),
};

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
