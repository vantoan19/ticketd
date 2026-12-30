import { SidebarMenuButton } from "@/components/ui/sidebar";
import { orderSidebarList } from "./sidebar-list-order";
import { SidebarList, SidebarRecordLabel } from "./SidebarList";
import type { SidebarListRead, SidebarLists } from "./use-sidebar-lists";
import { agentActivity } from "@/features/agents/activity";
import { AgentFace } from "@/features/agents/AgentFace";
import type { AgentRoute } from "@/features/agents/route";
import type { useAgentReads } from "@/features/agents/use-agent-reads";
import { useChatList } from "@/features/chats/chat-contexts";

type AgentReads = ReturnType<typeof useAgentReads>;

export function SidebarAgentsList({
  agents,
  agentChats,
  work,
  open,
  onOpen,
  lists,
  read,
  onError,
}: {
  agents: NonNullable<AgentReads["agents"]["value"]>;
  agentChats: NonNullable<AgentReads["agentChats"]["value"]>;
  work: NonNullable<AgentReads["work"]["value"]>;
  open: string | null;
  onOpen: (route: AgentRoute) => void;
  lists: SidebarLists;
  read: SidebarListRead;
  onError: (message: string) => void;
}) {
  const chats = useChatList("active", true);
  const activity = agentActivity({
    agents,
    agentChats,
    chats: chats?.chats ?? [],
    work,
    unavailable: new Map(),
  });
  const { visible, hidden } = orderSidebarList(
    agents,
    lists.pins?.agents ?? [],
    lists.opened,
    lists.selectionForOrder("agents", open),
  );
  return (
    <SidebarList
      kind="agents"
      label="Personal Agents"
      visible={visible}
      hidden={hidden}
      selected={open}
      lists={lists}
      read={read}
      onError={onError}
      row={(agent) => (
        <SidebarMenuButton
          isActive={agent.id === open}
          onClick={() => onOpen({ page: "home", agentId: agent.id })}
        >
          <AgentFace agent={agent} size={18} />{" "}
          <SidebarRecordLabel name={agent.name} />{" "}
          <span className="sidebar-count">
            {activity.get(agent.id)?.now.kind === "needs" && (
              <span className="sr-only">Needs you</span>
            )}
            <span>@{agent.handle}</span>
          </span>
        </SidebarMenuButton>
      )}
    />
  );
}
