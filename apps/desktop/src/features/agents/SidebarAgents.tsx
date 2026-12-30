import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { SidebarList } from "@/components/layout/SidebarList";
import type { SidebarLists } from "@/components/layout/use-sidebar-lists";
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
  lists,
  onError,
}: {
  /** The Agents page on screen, if Agents is. */
  current: AgentRoute | null;
  active: boolean;
  onOpen: (route: AgentRoute) => void;
  onOpenDirectory: () => void;
  lists: SidebarLists;
  onError: (message: string) => void;
}) {
  const reads = useAgentReads();
  const agents = reads.agents.value;
  const agentId = current && "agentId" in current ? current.agentId : null;
  const open = agents?.some((agent) => agent.id === agentId) ? agentId : null;
  const read = {
    known: agents !== undefined,
    failure: reads.agents.failure,
    retry: reads.agents.retry,
  };
  return (
    <div
      className="sidebar-group"
      data-open={lists.revealed.has("agents") || undefined}
    >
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
      {lists.workspaceId && agents?.length ? (
        <LazySidebarAgentsList
          agents={agents}
          agentChats={reads.agentChats.value ?? EMPTY_AGENT_CHATS}
          work={reads.work.value ?? EMPTY_AGENT_WORK}
          open={open}
          onOpen={onOpen}
          lists={lists}
          read={read}
          onError={onError}
        />
      ) : (
        <SidebarList
          kind="agents"
          label="Personal Agents"
          lists={lists}
          read={read}
          visible={[]}
          hidden={[]}
          selected={null}
          row={() => null}
          onError={onError}
        />
      )}
    </div>
  );
}
