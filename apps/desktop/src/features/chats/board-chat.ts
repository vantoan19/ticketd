import { createContext } from "react";
import type { NoteChange } from "@/features/whiteboards/api";

/** What a Chat in a tab can do with the board beside it. */
export type BoardChat = {
  /** Writes an answer's words on the board, under the Agent's name. */
  keep: (text: string) => void;
  show: (noteId: string | string[]) => void;
  boardId: string;
  /** The open Chat says which Agent its answers come from. */
  opened: (harnessId: string) => void;
};

export const BoardChatContext = createContext<BoardChat | null>(null);

/** Bubbles from selected words to the board Chat that holds them; `detail` is the words. */
export const KEEP_NOTE = "ticketd:keep-note";
/**
 * Notes a Chat's Restore put back. The board on screen takes it as one of the
 * person's steps and says so itself (`preventDefault`).
 */
export const RESTORED_NOTES = "ticketd:restored-notes";
export type RestoredNotes = {
  boardId: string;
  step: { kind: "change"; before: NoteChange[]; after: NoteChange[] } | null;
  message: string;
};
/** Asks a board to bring a note into view; `detail` is `{ boardId, noteId, kept }` (`kept`: the note just saved from the Chat). */
export const SHOW_NOTE = "ticketd:show-note";
