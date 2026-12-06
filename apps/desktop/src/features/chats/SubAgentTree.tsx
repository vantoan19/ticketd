import {
  useId,
  type Dispatch,
  type KeyboardEvent,
  type SetStateAction,
} from "react";
import { Bot, ChevronRight, LoaderCircle } from "lucide-react";
import { Button } from "@/components/ui/button";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { IconButton } from "@/components/ui/icon-button";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { Count } from "@/components/ui/count";
import { StatusDot } from "@/components/ui/status-dot";
import type {
  ChatState,
  SubAgent,
  TranscriptItem,
} from "@/features/chats/client";
import { SubAgentRows } from "@/features/chats/chat-menus";
import {
  useChatMenuActions,
  type ChatMenuActions,
} from "@/features/chats/chat-menu-actions";
import { HarnessMark } from "@/features/chats/HarnessMark";
import type { AgentBranch } from "@/features/chats/sub-agents";

const outcome: Record<SubAgent["status"], string> = {
  running: "Working",
  completed: "Done",
  failed: "Failed",
  stopped: "Stopped",
  lost: "Contact lost",
};

type Filter = "all" | "live" | "attention";

const filterBranches: Record<Filter, (branch: AgentBranch) => boolean> = {
  all: () => true,
  live: (branch) => branch.live,
  attention: (branch) => branch.needsApproval,
};

export type AgentTreeState = {
  filter: Filter;
  showEarlier: boolean;
  expanded: ReadonlyMap<string, boolean>;
};

type TreeControls = {
  selected: string | null;
  filter: Filter;
  expanded: ReadonlyMap<string, boolean>;
  select: (id: string | null) => void;
  setBranchOpen: (id: string, open: boolean) => void;
  actions: ChatMenuActions;
  /** What a sub-agent last answered, for Copy final response. */
  finalResponse: (id: string) => string | undefined;
};

function Branch({
  branch,
  controls,
}: {
  branch: AgentBranch;
  controls: TreeControls;
}) {
  const { agent, depth, children, approval, needsApproval, live } = branch;
  const listId = useId();
  const visible = children.filter(filterBranches[controls.filter]);
  const open = controls.expanded.get(agent.id) ?? (live || needsApproval);
  const attention = approval || (!open && needsApproval);
  const step = agent.status === "running" ? agent.current_step : undefined;
  const detail = approval
    ? "Approval needed"
    : attention
      ? "Approval needed in this branch"
      : outcome[agent.status];
  return (
    <li>
      <div className="chat-tree-row">
        {visible.length > 0 ? (
          <IconButton
            size="icon-xs"
            label={`${open ? "Collapse" : "Expand"} ${agent.title}`}
            aria-expanded={open}
            aria-controls={listId}
            data-chat-tree-branch=""
            onClick={() => controls.setBranchOpen(agent.id, !open)}
          >
            <ChevronRight aria-hidden />
          </IconButton>
        ) : (
          <span data-chat-tree-branch="" />
        )}
        <ContextMenuTarget
          label={`${agent.title} actions`}
          ring="row"
          selected={controls.selected === agent.id}
          menu={() => (
            <SubAgentRows
              running={agent.status === "running"}
              needsApproval={approval}
              finalResponse={controls.finalResponse(agent.id)}
              actions={controls.actions}
              onShow={() => controls.select(agent.id)}
              onApproval={() => controls.select(agent.id)}
            />
          )}
        >
          <Button
            variant="ghost"
            size="compact"
            aria-current={controls.selected === agent.id || undefined}
            aria-label={`${agent.title}, ${detail}`}
            data-sub-agent={`tree:${agent.id}`}
            data-chat-tree-select="agent"
            onClick={() => controls.select(agent.id)}
          >
            {attention ? (
              <StatusDot tone="attention" size={6} />
            ) : agent.status === "running" ? (
              <LoaderCircle className="chat-spin" aria-hidden />
            ) : agent.status === "completed" ? (
              <StatusDot tone="positive" size={6} />
            ) : (
              <Bot aria-hidden />
            )}
            <span className="chat-tree-row-label">
              <span className="truncate">{agent.title}</span>
              {(approval || step) && (
                <span className="chat-tree-row-detail truncate">
                  {approval ? "Approval needed" : step}
                </span>
              )}
            </span>
            {depth >= 5 && <span className="chat-tree-meta">L{depth}</span>}
          </Button>
        </ContextMenuTarget>
      </div>
      {visible.length > 0 && open && (
        <ul
          id={listId}
          className="chat-tree-children"
          data-flat={depth >= 4 || undefined}
        >
          {visible.map((child) => (
            <Branch key={child.agent.id} branch={child} controls={controls} />
          ))}
        </ul>
      )}
    </li>
  );
}

/** Arrow keys move between visible conversation rows, leaving filter shortcuts alone. */
function moveInTree(event: KeyboardEvent<HTMLDivElement>) {
  if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
  const row = (event.target as HTMLElement)
    .closest(".chat-tree-row")
    ?.querySelector<HTMLButtonElement>("[data-sub-agent]");
  const rows = [
    ...event.currentTarget.querySelectorAll<HTMLButtonElement>(
      "[data-sub-agent]",
    ),
  ];
  const at = rows.indexOf(row ?? (event.target as HTMLButtonElement));
  const next =
    at === -1 ? undefined : rows[at + (event.key === "ArrowDown" ? 1 : -1)];
  if (!next) return;
  event.preventDefault();
  next.focus();
}

export function SubAgentTree({
  chat,
  items = [],
  branches,
  selected,
  select,
  state,
  setState,
}: {
  chat: ChatState;
  /** The Chat's transcript, where each sub-agent's responses are. */
  items?: readonly TranscriptItem[];
  branches: AgentBranch[];
  selected: string | null;
  select: (id: string | null) => void;
  state: AgentTreeState;
  setState: Dispatch<SetStateAction<AgentTreeState>>;
}) {
  const { filter, showEarlier, expanded } = state;
  const actions = useChatMenuActions();
  const controls: TreeControls = {
    actions,
    finalResponse: (id) => {
      for (const item of [...items].reverse())
        if (
          item.owner === id &&
          item.kind === "response" &&
          item.state === "complete" &&
          item.text.trim() !== ""
        )
          return item.text;
      return undefined;
    },
    selected,
    filter,
    expanded,
    select,
    setBranchOpen: (id, open) =>
      setState((current) => ({
        ...current,
        expanded: new Map(current.expanded).set(id, open),
      })),
  };
  const earlier = new Set(
    branches
      .filter((branch) => !branch.live && !branch.needsApproval)
      .sort((a, b) =>
        (b.agent.ended_at ?? b.agent.started_at).localeCompare(
          a.agent.ended_at ?? a.agent.started_at,
        ),
      )
      .slice(5),
  );
  const visible = branches.filter(
    (branch) =>
      filterBranches[filter](branch) && (showEarlier || !earlier.has(branch)),
  );
  const groupId = useId();
  return (
    <section className="chat-agent-region" aria-label="Agents">
      <div className="chat-tree-header">
        <span>
          Agents <Count>{chat.sub_agents.length}</Count>
        </span>
        <SegmentedControl
          aria-label="Filter agents"
          value={filter}
          onValueChange={(value) =>
            setState((current) => ({ ...current, filter: value }))
          }
          options={[
            { value: "all", label: "All" },
            { value: "live", label: "Live" },
            {
              value: "attention",
              label: "Attention",
              ...(branches.some((branch) => branch.needsApproval) && {
                attention: "approval needed",
              }),
            },
          ]}
        />
      </div>
      <div className="chat-tree-scroll" onKeyDown={moveInTree}>
        <Button
          variant="ghost"
          size="compact"
          aria-current={selected === null || undefined}
          data-sub-agent="tree:main"
          data-chat-tree-select="main"
          onClick={() => select(null)}
        >
          <HarnessMark
            harness={chat.harness.id}
            name={chat.harness.name}
            decorative
          />
          Main Chat
        </Button>
        <ul id={groupId} className="chat-tree-roots">
          {visible.map((branch) => (
            <Branch key={branch.agent.id} branch={branch} controls={controls} />
          ))}
        </ul>
        {filter === "all" && earlier.size > 0 && (
          <Button
            variant="ghost"
            size="compact-caption"
            aria-expanded={showEarlier}
            aria-controls={groupId}
            onClick={() =>
              setState((current) => ({
                ...current,
                showEarlier: !current.showEarlier,
              }))
            }
          >
            {showEarlier ? "Hide earlier" : `Show ${earlier.size} earlier`}
          </Button>
        )}
      </div>
    </section>
  );
}
