import { useEffect, useState } from "react";
import type { ChatClient } from "@/features/chats/client";
import type { ChatAgents } from "@/features/chats/recipient";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { keepUnchanged } from "@/lib/workspace-reads";

/**
 * The saved Agents of one Chat, read again when `messages` changes. A Chat works
 * without them: a failed read offers nobody and keeps what was already known.
 */
export function useChatAgents(
  client: ChatClient,
  id: string,
  messages: string,
) {
  const change = useWorkspaceChange();
  const [read, setRead] = useState<{ id: string; agents: ChatAgents }>();
  useEffect(() => {
    let current = true;
    client.agents?.(id).then(
      (agents) =>
        current && setRead((last) => keepUnchanged(last, { id, agents })),
      () => {},
    );
    return () => {
      current = false;
    };
  }, [client, id, messages, change]);
  return read?.id === id ? read.agents : undefined;
}
