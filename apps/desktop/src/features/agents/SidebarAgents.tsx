import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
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
  active,
  onOpen,
  onOpenDirectory,
}: {
  /** The Agents page on screen, if Agents is. */
  current: AgentRoute | null;
  active: boolean;
  onOpen: (route: AgentRoute) => void;
  onOpenDirectory: () => void;
}) {
  const reads = useAgentReads();
  const agents = reads.agents.value;
  const agentId = current && "agentId" in current ? current.agentId : null;
  const open = agents?.some((agent) => agent.id === agentId) ? agentId : null;
  return (
    <div className="sidebar-group">
      <div className="sidebar-heading">
        <button
          type="button"
          className="sidebar-heading-link"
          aria-current={active && !open ? "page" : undefined}
          onClick={onOpenDirectory}
        >
          Personal Agents
        </button>
        <IconButton
          label="New Agent"
          size="icon-row-action"
          onClick={() => onOpen({ page: "new" })}
        >
          <DesktopIcon name="Plus" />
        </IconButton>
      </div>
      {agents && agents.length > 0 && (
        <LazySidebarAgentsList
          agents={agents}
          agentChats={reads.agentChats.value ?? EMPTY_AGENT_CHATS}
          work={reads.work.value ?? EMPTY_AGENT_WORK}
          open={open}
          onOpen={onOpen}
        />
      )}
    </div>
  );
}
