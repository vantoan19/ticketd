import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import {
  SidebarMenu,
  SidebarMenuButton,
  SidebarMenuItem,
} from "@/components/ui/sidebar";
import { Tooltip } from "@/components/ui/tooltip";
import { useRecentFirst } from "@/components/layout/use-folded-rows";
import { agentActivity } from "@/features/agents/activity";
import { AgentFace } from "@/features/agents/AgentFace";
import type { AgentRoute } from "@/features/agents/route";
import type { useAgentReads } from "@/features/agents/use-agent-reads";
import { useChatList } from "@/features/chats/chat-contexts";
import "@/features/agents/agent-face.css";

const SHOWN = 3;

type AgentReads = ReturnType<typeof useAgentReads>;

export function SidebarAgentsList({
  agents,
  agentChats,
  work,
  current,
  onOpen,
  onOpenDirectory,
}: {
  agents: NonNullable<AgentReads["agents"]["value"]>;
  agentChats: NonNullable<AgentReads["agentChats"]["value"]>;
  work: NonNullable<AgentReads["work"]["value"]>;
  current: AgentRoute | null;
  onOpen: (route: AgentRoute) => void;
  onOpenDirectory: () => void;
}) {
  const chats = useChatList("active", true);
  const recentFirst = useRecentFirst();
  const activity = agentActivity({
    agents,
    agentChats,
    chats: chats?.chats ?? [],
    work,
    unavailable: new Map(),
  });
  const open = current?.page === "home" ? current.agentId : null;
  const shown = recentFirst(agents).filter(
    (agent, index) => index < SHOWN || agent.id === open,
  );
  return (
    <div className="sidebar-group">
      <div className="sidebar-heading">
        <button
          type="button"
          className="sidebar-heading-link"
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
      <nav aria-label="Personal Agents" className="sidebar-nav">
        <SidebarMenu>
          {shown.map((agent) => {
            const needs = activity.get(agent.id)?.now.kind === "needs";
            return (
              <SidebarMenuItem key={agent.id}>
                <SidebarMenuButton
                  isActive={agent.id === open}
                  onClick={() => onOpen({ page: "home", agentId: agent.id })}
                >
                  <AgentFace agent={agent} size={18} />{" "}
                  <Tooltip content={agent.name} overflowOnly>
                    <span className="sidebar-label">{agent.name}</span>
                  </Tooltip>
                  <span className="sidebar-count">
                    {needs && <span className="sr-only">Needs you</span>}
                    <span>@{agent.handle}</span>
                  </span>
                </SidebarMenuButton>
              </SidebarMenuItem>
            );
          })}
        </SidebarMenu>
      </nav>
    </div>
  );
}
