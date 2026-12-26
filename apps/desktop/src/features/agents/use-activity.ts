import { useEffect, useMemo } from "react";
import { agentActivity, type AgentActivity } from "@/features/agents/activity";
import {
  agentChatsRead,
  agentsRead,
  agentWorkRead,
} from "@/features/agents/reads";
import { useChatFeature, useChatList } from "@/features/chats/use-chats";
import { useAgentChecks } from "@/features/settings/agent-checks";
import { skip, useRead } from "@/lib/workspace-reads";

const NONE: ReadonlyMap<string, AgentActivity> = new Map();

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

/** The saved Agents with what each is doing now. */
export function useAgentActivity() {
  const { agents, agentChats, work } = useAgentReads();
  const chats = useChatList("active", true);
  // Reads the Chat apps once; the Settings pages and New Chat keep them fresh.
  const { checks } = useAgentChecks({ readOnShow: false });

  const activity = useMemo(
    () =>
      agents.value
        ? agentActivity({
            agents: agents.value,
            agentChats: agentChats.value ?? [],
            chats: chats?.chats ?? [],
            work: work.value ?? [],
            unavailable: new Map(
              checks.harnesses
                .filter((row) => !row.usable && row.status !== "unknown")
                .map((row) => [row.id, row.word?.word ?? "Unavailable"]),
            ),
          })
        : NONE,
    [agents.value, agentChats.value, chats?.chats, work.value, checks],
  );
  const failure = agentChats.failure ?? work.failure ?? null;
  return {
    agents: agents.value,
    agentChats: agentChats.value,
    activity,
    /** The lists are known; before that a row says nothing about what it does. */
    known:
      agents.value?.length === 0 ||
      (!!agentChats.value && !!work.value && (chats?.known ?? false)),
    failure,
    chatsFailure: chats?.error ?? null,
    retry: () => {
      void agentChats.retry();
      void work.retry();
      chats?.retry();
    },
  };
}
