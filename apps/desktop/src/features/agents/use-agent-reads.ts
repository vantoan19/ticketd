import { useEffect } from "react";
import {
  agentChatsRead,
  agentsRead,
  agentWorkRead,
} from "@/features/agents/reads-boot";
import { useChatFeature } from "@/features/chats/chat-contexts";
import { skip, useRead } from "@/lib/workspace-reads";

/** The saved Agents, their Chats and what they were asked, kept current as Chats change. */
export function useAgentReads() {
  const agents = useRead(agentsRead, null);
  // Nobody to look up: a Workspace without Agents asks for nothing more.
  const asked = agents.value?.length ? null : skip;
  const agentChats = useRead(agentChatsRead, asked);
  const work = useRead(agentWorkRead, asked);

  // A question's state and an Agent's Chats follow Chat events, not Workspace writes.
  const { revision } = useChatFeature();
  const { retry: retryChats } = agentChats;
  const { retry: retryWork } = work;
  useEffect(() => {
    if (!revision) return;
    void retryChats();
    void retryWork();
  }, [revision, retryChats, retryWork]);
  return { agents, agentChats, work };
}
