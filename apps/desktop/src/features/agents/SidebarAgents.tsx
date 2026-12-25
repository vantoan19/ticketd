import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import {
  SidebarMenu,
  SidebarMenuButton,
  SidebarMenuItem,
} from "@/components/ui/sidebar";
import { StatusDot } from "@/components/ui/status-dot";
import { Tooltip } from "@/components/ui/tooltip";
import { useRecentFirst } from "@/components/layout/use-folded-rows";
import { agentActivity } from "@/features/agents/activity";
import { AgentFace } from "@/features/agents/AgentFace";
import { agentChatsRead, agentsRead } from "@/features/agents/reads";
import type { AgentRoute } from "@/features/agents/route";
import { useChatList } from "@/features/chats/use-chats";
import { useRead } from "@/lib/workspace-reads";
import "@/features/agents/agents.css";

const SHOWN = 3;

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
  const agents = useRead(agentsRead, null).value ?? [];
  const agentChats = useRead(agentChatsRead, null).value ?? [];
  const chats = useChatList("active", true);
  const recentFirst = useRecentFirst();
  if (agents.length === 0) return null;
  const activity = agentActivity({
    agents,
    agentChats,
    chats: chats?.chats ?? [],
    work: [],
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
            size="icon-compact"
            onClick={() => onOpen({ page: "new" })}
          >
            <DesktopIcon name="Plus" size={14} />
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
                      {needs && (
                        <>
                          <StatusDot tone="attention" />
                          <span className="sr-only">Needs you</span>
                        </>
                      )}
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
