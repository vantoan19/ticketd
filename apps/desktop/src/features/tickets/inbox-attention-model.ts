import type { Entry as HistoryEntry } from "@/lib/api/history";
import type { Entry } from "@/lib/api/inbox";
import type { ChatStatus } from "@/features/chats/client";
import { needsYou as chatNeedsYou } from "@/features/chats/chat-status";

export type AttentionContext = {
  statuses: ReadonlyMap<string, string>;
  /** The Project status each reviewed ticket shows now. */
  projectStatuses?: ReadonlyMap<
    string,
    { id: string; name: string; color: string }
  >;
  /** Explicit device-local Undo restores one original review against an exact host transition. */
  restoredReviews?: ReadonlyMap<number, HistoryEntry>;
  reminders: ReadonlyMap<string, string | null>;
  latestStatusChanges: ReadonlyMap<string, HistoryEntry>;
  reviewEntryIds?: ReadonlyMap<string, number | null>;
};

/** Attribution names an agent only when supplied; absence never establishes a human. */
export function needsYou(
  entry: Entry,
  context: AttentionContext,
  now: Date,
): boolean {
  if (entry.kind === "status") {
    // Local changes stay in history even when they do not notify the Inbox.
    // An old review must not become urgent again in a later review cycle.
    const currentId = context.reviewEntryIds?.get(entry.reference);
    if (currentId !== undefined)
      return (
        entry.to_value === "In review" &&
        entry.editing_agent !== null &&
        entry.editing_agent !== "local-person" &&
        context.statuses.get(entry.reference) === "In review" &&
        (entry.id === currentId ||
          context.restoredReviews?.has(entry.id) === true)
      );
    const latest = context.latestStatusChanges.get(entry.reference);
    return (
      entry.to_value === "In review" &&
      entry.editing_agent !== null &&
      entry.editing_agent !== "local-person" &&
      context.statuses.get(entry.reference) === "In review" &&
      latest?.to_value === "In review" &&
      ((latest.editing_agent === entry.editing_agent &&
        new Date(entry.timestamp).getTime() >=
          new Date(latest.timestamp).getTime()) ||
        (!!context.restoredReviews?.get(entry.id) &&
          sameTransition(latest, context.restoredReviews.get(entry.id)!)))
    );
  }
  if (entry.kind === "reminder") {
    const due = context.reminders.get(entry.reference);
    return (
      !!due &&
      due === entry.to_value &&
      new Date(due).getTime() <= now.getTime()
    );
  }
  return false;
}

/** Chats waiting on the person: the Chat overview's own rule, deduplicated by Chat ID in first-seen order. */
export function waitingChats<T extends { id: string; status: ChatStatus }>(
  chats: T[],
): T[] {
  const seen = new Set<string>();
  const waiting: T[] = [];
  for (const chat of chats) {
    if (!chatNeedsYou(chat.status) || seen.has(chat.id)) continue;
    seen.add(chat.id);
    waiting.push(chat);
  }
  return waiting;
}

/** Exact host transition identity for an explicitly restored review, without rewriting attribution. */
export function sameTransition(first: HistoryEntry, second: HistoryEntry) {
  return (
    first.kind === second.kind &&
    first.from_value === second.from_value &&
    first.to_value === second.to_value &&
    first.timestamp === second.timestamp &&
    first.editing_agent === second.editing_agent
  );
}
