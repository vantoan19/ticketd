/**
 * The Design that is open beside a Chat. Its comments wait in that Chat's own box, so
 * the canvas shows no second field there.
 */
import { createContext, useSyncExternalStore } from "react";
import type { ComposerDraft } from "@/features/chats/drafts";

export const BesideChatContext = createContext<{
  chatId: string;
  /** The draft of that Chat's box. */
  box: ComposerDraft;
} | null>(null);

export type BesideDesign = {
  chatId: string;
  artifactId: string;
  versionId: string;
  title: string;
};

const shown = new WeakMap<ComposerDraft, BesideDesign>();
const listeners = new Set<() => void>();
const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => listeners.delete(listener);
};

/** Tells a Chat's box which Design stands beside it, until the returned call. */
export function showBeside(box: ComposerDraft, design: BesideDesign) {
  shown.set(box, design);
  for (const listener of listeners) listener();
  return () => {
    if (shown.get(box) !== design) return;
    shown.delete(box);
    for (const listener of listeners) listener();
  };
}

export const useBesideDesign = (box: ComposerDraft) =>
  useSyncExternalStore(subscribe, () => shown.get(box));

type Take = (words: string) => Promise<void>;
const takers = new WeakMap<ComposerDraft, Take>();

/** While comments wait beside a Chat, its box's Send hands them its words. */
export function takeWithWords(box: ComposerDraft, take: Take) {
  takers.set(box, take);
  return () => {
    if (takers.get(box) === take) takers.delete(box);
  };
}

export const takerOf = (box: ComposerDraft) => takers.get(box);
