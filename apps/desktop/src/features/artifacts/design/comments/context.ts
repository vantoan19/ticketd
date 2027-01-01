/** What the box and the field share. It changes with comments, never with a move. */
import type { FileLocator } from "@/lib/api/discussions";
import { createContext } from "react";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import type { DesignWaiting } from "@/lib/api/design-waiting";
import type { DesignQuestion } from "@/lib/api/design-questions";
import type { DesignHeldComment } from "@/lib/api/design-requests";
import type { Destination } from "../design-model";
import type { DraftStart } from "./use-draft";
import type { DesignPlace } from "../design-comments";
import type { PinItem } from "./pins";
import type { CommentState } from "../../discussion/design-states";
import type { Send } from "./use-send";

export type OpenBox = {
  /** A new box for each opening. */
  key: number;
  destination: Destination;
  place: DesignPlace;
  /** The Discussion whose thread the box shows; absent while writing a comment. */
  thread?: string;
  start: DraftStart;
  /** Why a change is asked for here and cannot be written in place. */
  why?: string;
  /** Opened from elsewhere, so the canvas goes to its screen. */
  travel?: boolean;
};

export type CanvasComments = {
  artifactId: string;
  /** The version on screen. */
  versionId: string;
  /** The list of screens on the canvas. */
  design: ArtifactDesign | null;
  /** Null where nothing can be sent: an older or unfinished version. */
  writable: boolean;
  waiting: DesignWaiting[];
  /** Comments of a request that ended without a result; they go with the next Send. */
  held: DesignHeldComment[];
  open: OpenBox | null;
  send: Send;
  /** What Agents ask about this Design, answered or not. */
  questions: DesignQuestion[];
  /** Answers one; true once the words are away. */
  answer: (question: DesignQuestion, words: string) => Promise<boolean>;
  removed: DesignWaiting | null;
  /** The chance to undo has passed. */
  forget: () => void;
  /** Reads what waits again. */
  reload: () => void;
  /** Opens what a pin stands for: a comment that waits, or what was said. */
  openPin: (
    discussionId: string,
    travel?: boolean,
    /** Where it is, for a comment with no pin here. */
    at?: FileLocator,
  ) => boolean;
  /** The comments behind one pin, while their list is open. */
  listing: { items: PinItem[]; name: string | null } | null;
  list: (items: PinItem[]) => void;
  unlist: () => void;
  /** An older version is on screen. */
  old: boolean;
  /** How the request that carries each comment stands. */
  states: ReadonlyMap<string, CommentState> | null;
  show: (waiting: DesignWaiting) => boolean;
  close: () => void;
  /** Starts the open box again with `words`, saying `why` it takes them. */
  reword: (words: string, why: string) => void;
  remove: (discussionId: string) => Promise<void>;
  undo: () => Promise<void>;
  /** Sends everything that waits, with what was typed in the field. */
  sendAll: (words?: string) => Promise<boolean>;
};

export const CommentsContext = createContext<CanvasComments | null>(null);
