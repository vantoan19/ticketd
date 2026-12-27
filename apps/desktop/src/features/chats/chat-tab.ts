import type { ChatClient } from "@/features/chats/client";
import { draftOf } from "@/features/chats/drafts";
import { quoteDraft } from "@/features/chats/quotes";
import { isNewChat } from "@/features/tabs/closed-chats";
import type { OwnerTabs } from "@/features/tabs/owner-tabs";

/** Shows a Chat in the Tabs, keeping the tab it already has. */
export function openChatTab(store: OwnerTabs, chatId: string, title: string) {
  return store.open({ kind: "chat", chatId, title }, { keep: true });
}

/** The Markdown link to a Chat, as tickets, Documents and Chats resolve it. */
export const chatLink = (id: string, title: string) =>
  `[${title.replace(/[[\]]/g, "")}](ticketd://chat/${id})`;

/** Whether a New Chat tab holds anything the person wrote or attached. */
function newChatUsed(client: ChatClient, chatId: string) {
  const draft = draftOf(client, chatId).snapshot();
  return (
    draft.text.trim() !== "" ||
    draft.items.length > 0 ||
    draft.notes.length > 0 ||
    Boolean(draft.pendingCreate) ||
    quoteDraft(chatId).length > 0
  );
}

/** The New Chats each owner's Tabs started. A closed one keeps its draft. */
const started = new WeakMap<OwnerTabs, string[]>();

/**
 * A new Chat takes the place of one nobody has used, and one closed with words
 * in it comes back. Returns its tab's key.
 */
export function startChatTab(client: ChatClient, store: OwnerTabs) {
  const open = store
    .snapshot()
    .open.flatMap((tab) =>
      tab.kind === "chat" && isNewChat(tab.chatId) ? [tab] : [],
    );
  const ids = started.get(store) ?? [];
  const parked = [...ids]
    .reverse()
    .find(
      (id) => !open.some((tab) => tab.chatId === id) && newChatUsed(client, id),
    );
  const chatId = parked ?? `new:${crypto.randomUUID()}`;
  if (!parked) started.set(store, [...ids, chatId]);
  const unused = open.filter((tab) => !newChatUsed(client, tab.chatId));
  const key = openChatTab(store, chatId, "New Chat");
  for (const tab of unused) store.close(tab.key);
  return key;
}
