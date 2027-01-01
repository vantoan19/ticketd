/** What the line above the field and the canvas ask of the edits by hand. */
import { createContext } from "react";
import type { DesignChoice, DesignHand } from "@/lib/api/design-hand";
import type { CombineSide } from "@/lib/api/bindings/CombineSide";

export type HandLineState =
  /** What you changed, with Undo and Save version. */
  | { kind: "draft"; words: string }
  | { kind: "saved"; number: number }
  | { kind: "failed"; words: string }
  /** The draft cannot be read, so all there is to do is to let it go. */
  | { kind: "unreadable"; words: string };

export type HandActions = {
  line: HandLineState | null;
  saving: boolean;
  /** Edits a Send would save first. */
  unsaved: number;
  undo: () => void;
  redo: () => void;
  save: () => void;
  discard: () => void;
  /** What you and a newer version both changed; nothing is saved before it is decided. */
  choices: DesignChoice[];
  /** The current version, once there is a draft. */
  number: number | null;
  /** The draft itself, for what a newer version did to it. */
  draft: DesignHand | null;
  decide: (choice: string, side: CombineSide) => void;
  /** The panel with the choices. */
  reviewing: boolean;
  review: (open: boolean) => void;
};

export const HandContext = createContext<HandActions | null>(null);
