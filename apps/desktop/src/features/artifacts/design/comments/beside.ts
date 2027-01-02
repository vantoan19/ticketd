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

const tell = () => {
  for (const listener of listeners) listener();
};

/** Tells a Chat's box which Design stands beside it, until the returned call. */
export function showBeside(box: ComposerDraft, design: BesideDesign) {
  shown.set(box, design);
  tell();
  return () => {
    if (shown.get(box) !== design) return;
    shown.delete(box);
    tell();
  };
}

export const useBesideDesign = (box: ComposerDraft) =>
  useSyncExternalStore(subscribe, () => shown.get(box));

type Take = (words: string) => Promise<void>;
const takers = new WeakMap<ComposerDraft, { take: Take; alone: boolean }>();
/**
 * While comments wait beside a Chat, its box's Send hands them its words. `alone`
 * says there are comments to send, so that Send works with an empty box too.
 */
export function takeWithWords(box: ComposerDraft, take: Take, alone: boolean) {
  const taker = { take, alone };
  takers.set(box, taker);
  tell();
  return () => {
    if (takers.get(box) !== taker) return;
    takers.delete(box);
    tell();
  };
}

export const takerOf = (box: ComposerDraft) => takers.get(box)?.take;

/** Whether comments wait that the box's Send takes without any words. */
export const useCommentsWait = (box: ComposerDraft) =>
  useSyncExternalStore(subscribe, () => takers.get(box)?.alone ?? false);
