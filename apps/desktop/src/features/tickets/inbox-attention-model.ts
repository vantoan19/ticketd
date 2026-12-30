import type { Entry as HistoryEntry } from "@/lib/api/history";
import type { ChatStatus } from "@/features/chats/client";
import { needsYou as chatNeedsYou } from "@/features/chats/chat-status";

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
