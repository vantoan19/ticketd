import { useEffect, useMemo } from "react";
import { agentActivity, type AgentActivity } from "@/features/agents/activity";
import {
  agentChatsRead,
  agentsRead,
  agentWorkRead,
} from "@/features/agents/reads";
import { useChatFeature, useChatList } from "@/features/chats/use-chats";
import { useAgentChecks } from "@/features/settings/agent-checks";
import { useRead } from "@/lib/workspace-reads";

const NONE: ReadonlyMap<string, AgentActivity> = new Map();

/** The saved Agents with what each is doing now, kept current as Chats change. */
export function useAgentActivity() {
  const agents = useRead(agentsRead, null);
  const agentChats = useRead(agentChatsRead, null);
  const work = useRead(agentWorkRead, null);
  const chats = useChatList("active", true);
  // Reads the Chat apps once; the Settings pages and New Chat keep them fresh.
  const { checks } = useAgentChecks({ readOnShow: false });

  // A question's state and an Agent's Chats follow Chat events, not Workspace writes.
  const { revision } = useChatFeature();
  const { retry: retryChats } = agentChats;
  const { retry: retryWork } = work;
  useEffect(() => {
    if (!revision) return;
    void retryChats();
    void retryWork();
  }, [revision, retryChats, retryWork]);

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
    known: !!agentChats.value && !!work.value && (chats?.known ?? false),
    failure,
    chatsFailure: chats?.error ?? null,
    retry: () => {
      void retryChats();
      void retryWork();
      chats?.retry();
    },
  };
}
