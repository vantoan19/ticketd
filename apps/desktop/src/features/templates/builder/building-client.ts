import type { ChatClient } from "@/features/chats/client";

/** One for each draft: an unsent message is kept by the client it is typed to. */
const made = new WeakMap<ChatClient, Map<string, ChatClient>>();

/** The client whose new Chat builds this draft and can change nothing else. */
export function buildingClient(client: ChatClient, draftId: string) {
  const drafts = made.get(client) ?? new Map<string, ChatClient>();
  made.set(client, drafts);
  const found = drafts.get(draftId);
  if (found) return found;
  const building = new Proxy(client, {
    get: (target, property) =>
      property === "createChat"
        ? (input: Parameters<ChatClient["createChat"]>[0]) =>
            target.createChat({ ...input, template_draft: draftId })
        : Reflect.get(target, property),
  });
  drafts.set(draftId, building);
  return building;
}
