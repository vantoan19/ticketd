import {
  useId,
  type Dispatch,
  type KeyboardEvent,
  type SetStateAction,
} from "react";
import { Bot, ChevronRight, LoaderCircle } from "lucide-react";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { Count } from "@/components/ui/count";
import { StatusDot } from "@/components/ui/status-dot";
import {
  branchHasLiveWork,
  leavesOf,
  MAIN_OWNER,
  tasksByOwner,
  type OwnerLeaves,
} from "@/features/chats/activity-tree";
import type { OpenChatFile } from "@/features/chats/chat-file-tabs";
import type {
  BackgroundTask,
  ChatState,
  SubAgent,
  TranscriptItem,
} from "@/features/chats/client";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { SubAgentRows } from "@/features/chats/chat-menus";
import {
  useChatMenuActions,
  type ChatMenuActions,
} from "@/features/chats/chat-menu-actions";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { TaskLeaf } from "@/features/chats/TaskLeaf";
import type { AgentBranch } from "@/features/chats/sub-agents";
import { useNow } from "@/features/chats/use-now";

const outcome: Record<SubAgent["status"], string> = {
  running: "Working",
  completed: "Done",
  failed: "Failed",
  stopped: "Stopped",
  lost: "Contact lost",
};

type Filter = "all" | "live" | "tasks" | "attention";

export type AgentTreeState = {
  filter: Filter;
  showEarlier: boolean;
  expanded: ReadonlyMap<string, boolean>;
  /** Owners whose finished tasks are all shown, not the latest few. */
  earlierTasks: ReadonlySet<string>;
};

type TreeControls = {
  selected: string | null;
  filter: Filter;
  expanded: ReadonlyMap<string, boolean>;
  groups: ReadonlyMap<string, BackgroundTask[]>;
  earlierTasks: ReadonlySet<string>;
  now: number;
  chatId: string;
  harness: string;
  openFile: OpenChatFile;
  select: (id: string | null) => void;
  actions: ChatMenuActions;
  /** What a sub-agent last answered, for Copy final response. */
  finalResponse: (id: string) => string | undefined;
  setBranchOpen: (id: string, open: boolean) => void;
  toggleTasks: (owner: string) => void;
};

const showsBranch = (
  filter: Filter,
  branch: AgentBranch,
  groups: ReadonlyMap<string, BackgroundTask[]>,
) =>
  filter === "live"
    ? branchHasLiveWork(branch, groups)
    : filter === "attention"
      ? branch.needsApproval
      : true;

/** An owner's task leaves, then `Show N earlier tasks` when finished ones are held back. */
function Leaves({
  owner,
  leaves,
  controls,
}: {
  owner: string;
  leaves: OwnerLeaves;
  controls: TreeControls;
}) {
  const open = controls.earlierTasks.has(owner);
  return (
    <>
      {leaves.shown.map((task) => (
        <TaskLeaf
          key={task.id}
          chatId={controls.chatId}
          harness={controls.harness}
          task={task}
          now={controls.now}
          openFile={controls.openFile}
        />
      ))}
      {(leaves.hidden > 0 || (open && leaves.foldable)) && (
        <li>
          <Button
            variant="ghost"
            size="compact-caption"
            data-chat-tree-more=""
            aria-expanded={open}
            onClick={() => controls.toggleTasks(owner)}
          >
            {open
              ? "Show fewer"
              : `Show ${leaves.hidden} earlier ${leaves.hidden === 1 ? "task" : "tasks"}`}
          </Button>
        </li>
      )}
    </>
  );
}

const leavesFor = (owner: string, controls: TreeControls): OwnerLeaves =>
  controls.filter === "attention"
    ? { shown: [], hidden: 0, foldable: false }
    : leavesOf(controls.groups.get(owner), {
        liveOnly: controls.filter === "live",
        expanded: controls.earlierTasks.has(owner),
      });

function Branch({
  branch,
  controls,
}: {
  branch: AgentBranch;
  controls: TreeControls;
}) {
  const { agent, depth, children, approval, needsApproval, live } = branch;
  const listId = useId();
  const visible = children.filter((child) =>
    showsBranch(controls.filter, child, controls.groups),
  );
  const leaves = leavesFor(agent.id, controls);
  const hasContent =
    visible.length > 0 || leaves.shown.length > 0 || leaves.hidden > 0;
  const liveWork = live || branchHasLiveWork(branch, controls.groups);
  const open = controls.expanded.get(agent.id) ?? liveWork;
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
        {hasContent ? (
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
      {hasContent && open && (
        <ul
          id={listId}
          className="chat-tree-children"
          data-flat={depth >= 4 || undefined}
          data-live={liveWork || undefined}
        >
          <Leaves owner={agent.id} leaves={leaves} controls={controls} />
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
    ?.querySelector<HTMLButtonElement>("[data-chat-tree-select]");
  const rows = [
    ...event.currentTarget.querySelectorAll<HTMLButtonElement>(
      "[data-chat-tree-select]",
    ),
  ];
  const at = rows.indexOf(row ?? (event.target as HTMLButtonElement));
  const next =
    at === -1 ? undefined : rows[at + (event.key === "ArrowDown" ? 1 : -1)];
  if (!next) return;
  event.preventDefault();
  next.focus();
}

const countApprovals = (branches: readonly AgentBranch[]): number =>
  branches.reduce(
    (total, branch) =>
      total + (branch.approval ? 1 : 0) + countApprovals(branch.children),
    0,
  );

/** The sub-agents in tree order, flat, for the Tasks filter's owner labels. */
const flatten = (branches: readonly AgentBranch[]): AgentBranch[] =>
  branches.flatMap((branch) => [branch, ...flatten(branch.children)]);

/**
 * The Chat's Activity: Main Chat, its sub-agents, and the background tasks each
 * one started, one line per task. Hidden by the caller when both are zero.
 */
export function SubAgentTree({
  chat,
  branches,
  selected,
  select,
  openFile,
  state,
  setState,
  items = [],
}: {
  chat: ChatState;
  branches: AgentBranch[];
  selected: string | null;
  select: (id: string | null) => void;
  openFile: OpenChatFile;
  state: AgentTreeState;
  setState: Dispatch<SetStateAction<AgentTreeState>>;
  /** The Chat's transcript, where each sub-agent's responses are. */
  items?: readonly TranscriptItem[];
}) {
  const actions = useChatMenuActions();
  const { showEarlier, expanded, earlierTasks } = state;
  const approvals = countApprovals(branches);
  // The attention filter only exists while something needs the person.
  const filter =
    state.filter === "attention" && !approvals ? "all" : state.filter;
  const groups = tasksByOwner(
    chat.background_tasks,
    new Set(chat.sub_agents.map((agent) => agent.id)),
  );
  const now = useNow(
    chat.background_tasks.some((task) => task.state === "running"),
  );
  const controls: TreeControls = {
    selected,
    filter,
    expanded,
    groups,
    earlierTasks,
    now,
    chatId: chat.id,
    harness: chat.harness.name,
    openFile,
    select,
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
    setBranchOpen: (id, open) =>
      setState((current) => ({
        ...current,
        expanded: new Map(current.expanded).set(id, open),
      })),
    toggleTasks: (owner) =>
      setState((current) => {
        const next = new Set(current.earlierTasks);
        if (!next.delete(owner)) next.add(owner);
        return { ...current, earlierTasks: next };
      }),
  };
  const earlier = new Set(
    branches
      .filter((branch) => !branchHasLiveWork(branch, groups))
      .sort((a, b) =>
        (b.agent.ended_at ?? b.agent.started_at).localeCompare(
          a.agent.ended_at ?? a.agent.started_at,
        ),
      )
      .slice(5),
  );
  const visible = branches.filter(
    (branch) =>
      showsBranch(filter, branch, groups) &&
      (showEarlier || !earlier.has(branch)),
  );
  const mainLeaves = leavesFor(MAIN_OWNER, controls);
  const groupId = useId();
  const filterOptions = [
    { value: "all" as const, label: "All" },
    { value: "live" as const, label: "Live" },
    { value: "tasks" as const, label: "Tasks" },
    ...(approvals
      ? [
          {
            value: "attention" as const,
            label: String(approvals),
            attention: "needs you",
            title: "Needs you",
          },
        ]
      : []),
  ];
  const owners =
    filter === "tasks"
      ? [
          ...(groups.has(MAIN_OWNER)
            ? [
                {
                  key: MAIN_OWNER,
                  branch: undefined as AgentBranch | undefined,
                },
              ]
            : []),
          ...flatten(branches)
            .filter((branch) => groups.has(branch.agent.id))
            .map((branch) => ({
              key: branch.agent.id,
              branch: branch as AgentBranch | undefined,
            })),
        ]
      : [];
  const empty =
    filter === "tasks"
      ? owners.length === 0 && "No background tasks."
      : filter === "live"
        ? mainLeaves.shown.length === 0 &&
          visible.length === 0 &&
          "Nothing running."
        : false;
  return (
    <section className="chat-agent-region" aria-label="Activity">
      <div className="chat-tree-header">
        <span>
          Activity{" "}
          <Count>{chat.sub_agents.length + chat.background_tasks.length}</Count>
        </span>
        <SegmentedControl
          aria-label="Filter activity"
          value={filter}
          onValueChange={(value) =>
            setState((current) => ({ ...current, filter: value }))
          }
          options={filterOptions}
        />
      </div>
      <div className="chat-tree-scroll" onKeyDown={moveInTree}>
        {filter === "tasks" ? (
          <ul className="chat-tree-owners">
            {owners.map(({ key, branch }) => (
              <li key={key}>
                <div className="chat-tree-owner">
                  {branch ? (
                    <>
                      <Bot aria-hidden />
                      <span className="truncate">{branch.agent.title}</span>
                      <span className="chat-tree-pill">L{branch.depth}</span>
                    </>
                  ) : (
                    <>
                      <HarnessMark
                        harness={chat.harness.id}
                        name={chat.harness.name}
                        decorative
                      />
                      <span className="truncate">Main Chat</span>
                    </>
                  )}
                </div>
                <ul className="chat-tree-flat">
                  <Leaves
                    owner={key}
                    leaves={leavesFor(key, controls)}
                    controls={controls}
                  />
                </ul>
              </li>
            ))}
          </ul>
        ) : (
          <>
            <div className="chat-tree-row">
              <span data-chat-tree-branch="" />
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
                <span className="truncate">Main Chat</span>
              </Button>
            </div>
            <ul
              id={groupId}
              className="chat-tree-roots chat-tree-children"
              data-live=""
            >
              <Leaves
                owner={MAIN_OWNER}
                leaves={mainLeaves}
                controls={controls}
              />
              {visible.map((branch) => (
                <Branch
                  key={branch.agent.id}
                  branch={branch}
                  controls={controls}
                />
              ))}
              {filter === "all" && earlier.size > 0 && (
                <li>
                  <Button
                    variant="ghost"
                    size="compact-caption"
                    data-chat-tree-more=""
                    aria-expanded={showEarlier}
                    aria-controls={groupId}
                    onClick={() =>
                      setState((current) => ({
                        ...current,
                        showEarlier: !current.showEarlier,
                      }))
                    }
                  >
                    {showEarlier
                      ? "Hide earlier"
                      : `Show ${earlier.size} earlier`}
                  </Button>
                </li>
              )}
            </ul>
          </>
        )}
        {empty && <p className="chat-tree-empty">{empty}</p>}
      </div>
    </section>
  );
}
