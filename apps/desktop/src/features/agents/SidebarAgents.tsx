import { lazyView } from "@/app/lazy-view";
import type { AgentRoute } from "@/features/agents/route";
import { useAgentReads } from "@/features/agents/use-agent-reads";

const LazySidebarAgentsList = lazyView(() =>
  import("./SidebarAgentsList").then((module) => module.SidebarAgentsList),
);

type AgentReads = ReturnType<typeof useAgentReads>;
const EMPTY_AGENT_CHATS: NonNullable<AgentReads["agentChats"]["value"]> = [];
const EMPTY_AGENT_WORK: NonNullable<AgentReads["work"]["value"]> = [];

/** The Agents used lately, each a press from its Chat. */
export function SidebarAgents({
  current,
  onOpen,
  onOpenDirectory,
}: {
  /** The Agents page on screen, if Agents is. */
  current: AgentRoute | null;
  onOpen: (route: AgentRoute) => void;
  onOpenDirectory: () => void;
}) {
  const reads = useAgentReads();
  const agents = reads.agents.value;
  if (!agents || agents.length === 0) return null;
  return (
    <LazySidebarAgentsList
      agents={agents}
      agentChats={reads.agentChats.value ?? EMPTY_AGENT_CHATS}
      work={reads.work.value ?? EMPTY_AGENT_WORK}
      current={current}
      onOpen={onOpen}
      onOpenDirectory={onOpenDirectory}
    />
  );
}
