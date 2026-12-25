import { createContext, use, useContext } from "react";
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

/** What the sidebar's Inbox row shows. */
export const InboxBadgeContext = createContext<Pick<
  Attention,
  "entries" | "needsCount" | "reload"
> | null>(null);
export const useInboxBadge = () =>
  use(InboxBadgeContext) ?? use(InboxAttentionContext);

/** The reminders alone, for lists of tickets: the rest of attention changes with every Chat. */
export const TicketRemindersContext = createContext<
  Attention["reminders"] | null
>(null);
export const useTicketReminders = () =>
  use(TicketRemindersContext) ?? use(InboxAttentionContext)?.reminders ?? null;
