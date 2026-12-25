import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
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
  }),
);

export type Board = z.infer<typeof boardSchema>;
export type Note = z.infer<typeof noteSchema>;

/** The permanent board every Workspace has; the core seeds it with this id. */
export const SCRATCHPAD_BOARD_ID = "6b0b1d5e-93a4-4b5f-9a0e-2f4f3f0c7a11";

export const boardsRead = read({
  key: "boards",
  call: async () =>
    z.array(boardSchema).parse(await invoke("list_boards")),
  failure: "load Whiteboards",
});

export const boardNotesRead = read({
  key: "board-notes",
  call: async (boardId: string) =>
    z.array(noteSchema).parse(await invoke("board_notes", { boardId })),
  failure: "load notes",
});
