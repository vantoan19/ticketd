/** Where the words in the conversation lead. The viewer that holds the panel says how. */
import { createContext, useContext } from "react";
import type {
  TalkChange,
  TalkPin,
  TalkQuestion,
} from "@/lib/api/design-conversation";
import type { FileLocator } from "@/lib/api/discussions";

/** A screen of the Design on the canvas, by the name people use. */
export type TalkScreen = { id: string; title: string };

export type TalkActions = {
  artifactId: string;
  /** The version a chapter stands for. */
  showVersion: (versionId: string) => void;
  /** To where a comment was made. */
  goTo: (pin: TalkPin) => void;
  /** Moving a comment whose part is gone, where it is. */
  moveOf?: (pin: TalkPin) => { label: string; run: () => void } | undefined;
  /** To the Design as it was right after an answer, at this screen. */
  showChange: (change: TalkChange, screen: string) => void;
  /** The screens that words can name, and the way to one. */
  screens: TalkScreen[];
  showScreen: (screenId: string) => void;
  openChat: (chatId: string, messageId: string | null) => void;
  resolve: (discussionId: string, resolved: boolean) => void;
  /**
   * Answers an Agent's question; true once the words are away. Absent where nothing
   * can be answered, as on an earlier version.
   */
  answer?:
    ((question: TalkQuestion, words: string) => Promise<boolean>) | undefined;
  /** The questions as they stand now. */
  questions: TalkQuestion[];
  /** The number of a comment's pin on the canvas. */
  numberOf: (discussionId: string) => number | undefined;
  /** The number of a version. */
  versionNumber: (versionId: string) => number | undefined;
};

export const TalkContext = createContext<TalkActions | null>(null);

export function useTalkActions() {
  const actions = useContext(TalkContext);
  if (!actions) throw new Error("The conversation has no viewer");
  return actions;
}

/** Where on the Design a comment sits, as the canvas names it. */
export function whereIn(locator: FileLocator): string[] {
  if (locator.kind !== "design") return [];
  return locator.words ? [locator.words, locator.title] : [locator.title];
}
