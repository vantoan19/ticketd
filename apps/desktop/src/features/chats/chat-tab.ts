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

/**
 * A new Chat takes the place of one nobody has used, and one closed with words
 * in it comes back, unless an `empty` one is asked for. Returns its tab's key.
 */
export function startChatTab(
  client: ChatClient,
  store: OwnerTabs,
  { empty = false } = {},
) {
  const unused = store
    .snapshot()
    .open.filter(
      (tab) =>
        tab.kind === "chat" &&
        isNewChat(tab.chatId) &&
        !newChatUsed(client, tab.chatId),
    );
  const parked = empty
    ? undefined
    : [...store.closedNewChats()]
        .reverse()
        .find((id) => newChatUsed(client, id));
  const key = openChatTab(
    store,
    parked ?? `new:${crypto.randomUUID()}`,
    "New Chat",
  );
  for (const tab of unused) store.close(tab.key);
  return key;
}
