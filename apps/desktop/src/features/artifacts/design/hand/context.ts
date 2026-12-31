/** What the line above the field and the canvas ask of the edits by hand. */
import { createContext } from "react";

export type HandLineState =
  /** What you changed, with Undo and Save version. */
  | { kind: "draft"; words: string }
  /** The draft is on a version that is no longer current. */
  | { kind: "stale"; number: number | null }
  | { kind: "saved"; number: number }
  | { kind: "failed"; words: string };

export type HandActions = {
  line: HandLineState | null;
  saving: boolean;
  undo: () => void;
  redo: () => void;
  save: () => void;
  discard: () => void;
};

export const HandContext = createContext<HandActions | null>(null);
