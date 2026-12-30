import { useMemo } from "react";
import { agentActivity, type AgentActivity } from "@/features/agents/activity";
import { useAgentReads } from "@/features/agents/use-agent-reads";
import { useChatList } from "@/features/chats/chat-contexts";
import { useAgentChecks } from "@/features/chats/harness-store";

export { useAgentReads } from "@/features/agents/use-agent-reads";

const NONE: ReadonlyMap<string, AgentActivity> = new Map();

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
