import { expect, it } from "vitest";
import { openChatTab, startChatTab } from "@/features/chats/chat-tab";
import { draftOf } from "@/features/chats/drafts";
import { createMockChatClient } from "@/features/chats/mock-client";
import { createOwnerTabsRegistry } from "@/features/tabs/owner-tabs";

it("brings back a closed New Chat that holds words", () => {
  const client = createMockChatClient();
  const store = createOwnerTabsRegistry().forOwner({ kind: "board", id: "b" });
  const chats = () =>
    store
      .snapshot()
      .open.flatMap((tab) => (tab.kind === "chat" ? [tab.chatId] : []));

  const first = startChatTab(client, store);
  const [id] = chats();
  draftOf(client, id!).setText("Half a thought", []);
  store.close(first);
  startChatTab(client, store);

  expect(chats()).toEqual([id]);
  expect(draftOf(client, id!).snapshot().text).toBe("Half a thought");
});

it("brings back a New Chat restored after a restart and then closed", () => {
  const client = createMockChatClient();
  const store = createOwnerTabsRegistry().forOwner({ kind: "board", id: "b" });
  // A tab read back from the last run: nothing here started it.
  const restored = openChatTab(store, "new:restored", "New Chat");
  draftOf(client, "new:restored").setText("Half a thought", []);
  store.close(restored);
  startChatTab(client, store);

  expect(
    store
      .snapshot()
      .open.flatMap((tab) => (tab.kind === "chat" ? [tab.chatId] : [])),
  ).toEqual(["new:restored"]);
});
