import type { StatusLine } from "@/components/ui/use-status-line";
import { createContext, useContext } from "react";
import type { ChatSummary } from "@/features/chats/client";
import type { Entry } from "./inboxModel";
import type { Attention } from "./use-inbox-attention";

export type TriageSelection =
  | { kind: "entry"; entry: Entry; askForChange?: true }
  | { kind: "chat"; chat: ChatSummary };

export function selectedReviewNumber(
  entry: Entry,
  attention: Attention | null,
) {
  if (
    attention?.statuses.get(entry.reference) === "In review" &&
    (attention.reviewEntryIds?.get(entry.reference) === entry.id ||
      attention.restoredReviews?.has(entry.id))
  )
    return attention.reviewHistoryNumbers?.get(entry.reference);
}
export function triageId(selection: TriageSelection) {
  return selection.kind === "entry"
    ? `entry:${selection.entry.id}`
    : `chat:${selection.chat.id}`;
}
export const InboxTriageContext = createContext<{
  selection: TriageSelection | null;
  getSelectionVersion?: () => number;
  line: StatusLine;
  /** The Chat entry selected: it opens beside the list, with no triage card. */
  chatId: string | null;
  position: { index: number; total: number } | null;
  setPosition: (position: { index: number; total: number } | null) => void;
  adjacent: (direction: 1 | -1) => void;
  nextPlanReview?: (entry: Entry) => void;
  registerPlanReview?: (
    callback: (entry: Entry) => void,
    from: number | null,
  ) => void;
  registerWalk: (callback: (direction: 1 | -1) => void) => void;
  choose: (selection: TriageSelection | null) => void;
} | null>(null);
export function useInboxTriage() {
  return useContext(InboxTriageContext);
}
