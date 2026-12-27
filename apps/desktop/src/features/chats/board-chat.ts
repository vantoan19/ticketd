import { createContext } from "react";

/** What a Chat in a tab can do with the board beside it. */
export type BoardChat = {
  /** Writes an answer's words on the board, under the Agent's name. */
  keep: (text: string) => void;
  show: (noteId: string) => void;
  /** The open Chat says which Agent its answers come from. */
  opened: (harnessId: string) => void;
};

export const BoardChatContext = createContext<BoardChat | null>(null);

/** Bubbles from selected words to the board Chat that holds them; `detail` is the words. */
export const KEEP_NOTE = "ticketd:keep-note";
/** Asks a board to bring a note into view; `detail` is `{ boardId, noteId, kept }` (`kept`: just saved from the Chat). */
export const SHOW_NOTE = "ticketd:show-note";
