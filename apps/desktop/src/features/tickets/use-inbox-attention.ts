import { createContext, useContext } from "react";
import type { Entry } from "@/lib/api/inbox";
import type { ChatSummary } from "@/features/chats/client";
import type { FailureDescription } from "@/lib/api/describe-failure";
import type { AttentionContext } from "./inboxModel";
export type Attention = AttentionContext & {
  entries: Entry[];
  /** Every Chat the Chat overview counts as needing you, active or archived. */
  waitingChats: ChatSummary[];
  /** Active summaries shared by ticket state lanes; no per-row queries. */
  chats: ChatSummary[];
  needsCount: number;
  loading: boolean;
  error: FailureDescription | null;
  reload: () => void;
  reviewHistoryNumbers?: ReadonlyMap<string, number>;
  readLatest?: (isCurrentVisit: () => boolean) => Promise<Attention>;
  restoreReview?: (entry: Entry, statusHistoryNumber: number) => Promise<void>;
};
export const InboxAttentionContext = createContext<Attention | null>(null);
export const useInboxAttention = () => useContext(InboxAttentionContext);
