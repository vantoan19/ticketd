import type { ChatClient } from "@/features/chats/client";
import { clearQuoteDrafts } from "@/features/chats/quotes";

type DraftDiscarder = (client: ChatClient) => void;

const discarders = new Set<DraftDiscarder>();

/** Registers a chat-draft store's cleanup hook when the lazy drafts module loads. */
export function registerChatDraftDiscarder(discarder: DraftDiscarder): void {
  discarders.add(discarder);
}

/** Discards any loaded chat drafts and queued selection quotes for a replaced Workspace. */
export function discardLoadedChatDrafts(client: ChatClient): void {
  for (const discard of discarders) discard(client);
  clearQuoteDrafts();
}
