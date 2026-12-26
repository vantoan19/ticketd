import { agentsClient } from "@/features/agents/client";
import type { OpenAgents } from "@/features/agents/route";
import { useChatRequests } from "@/features/chats/use-chats";

/**
 * Opens an Agent's Chat where it lives: the Agent's own Home, or Chats for any
 * other one.
 */
export function useOpenItem(go: OpenAgents) {
  const { requestChat } = useChatRequests();
  const open = (chatId: string) =>
    requestChat({ kind: "open", chatId, retention: "active" });
  return (item: { agentId: string; chatId: string }) => {
    agentsClient.home(item.agentId).then(
      (home) =>
        home.chat_id === item.chatId
          ? go({ page: "home", agentId: item.agentId })
          : open(item.chatId),
      () => open(item.chatId),
    );
  };
}
