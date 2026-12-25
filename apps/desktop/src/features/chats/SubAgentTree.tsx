import {
  useContext,
  useId,
  useState,
  type Dispatch,
  type KeyboardEvent,
  type SetStateAction,
} from "react";
import { Bot, Check, ChevronDown, LoaderCircle } from "lucide-react";
import { RadioGroup } from "radix-ui";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { StatusDot } from "@/components/ui/status-dot";
import {
  branchHasLiveWork,
  leavesOf,
  MAIN_OWNER,
  tasksByOwner,
  type OwnerLeaves,
} from "@/features/chats/activity-tree";
import type { OpenChatFile } from "@/features/chats/chat-file-tabs";
import { SubAgentRows } from "@/features/chats/chat-menus";
import {
  useChatMenuActions,
  type ChatMenuActions,
} from "@/features/chats/chat-menu-actions";
import type {
  BackgroundTask,
  ChatState,
  SubAgent,
  TranscriptItem,
} from "@/features/chats/client";
import { duration } from "@/features/chats/model";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { TaskLeaf } from "@/features/chats/TaskLeaf";
import type { AgentBranch } from "@/features/chats/sub-agents";
import { useNow } from "@/features/chats/use-now";
import { TicketNavigation } from "@/features/tickets/navigation";
import {
  readDetailsSectionOpen,
  writeDetailsSectionOpen,
} from "@/features/tabs/record-tab-navigation";
import { mainObjectKey } from "@/features/tabs/tabs-storage";

const outcome: Record<SubAgent["status"], string> = {
  running: "Working",
  completed: "Done",
  failed: "Failed",
  stopped: "Stopped",
  lost: "Contact lost",
};

type Filter = "all" | "live" | "tasks";

export type AgentTreeState = {
  filter: Filter;
  showEarlier: boolean;
  /** Owners whose finished tasks are all shown, not the latest few. */
  earlierTasks: ReadonlySet<string>;
};

type TreeControls = {
  selected: string | null;
  filter: Filter;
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
  openTicket: ((reference: string) => void) | null;
  toggleTasks: (owner: string) => void;
};

const showsBranch = (
  filter: Filter,
  branch: AgentBranch,
  groups: ReadonlyMap<string, BackgroundTask[]>,
) => (filter === "live" ? branchHasLiveWork(branch, groups) : true);

function agentDuration(agent: SubAgent, now: number): string | undefined {
  const start = Date.parse(agent.started_at);
  if (!Number.isFinite(start)) return undefined;
  if (agent.status === "running") {
    return duration(Math.max(0, now - start));
  }
  if (agent.status === "completed" && agent.ended_at) {
    const end = Date.parse(agent.ended_at);
    if (Number.isFinite(end)) return duration(Math.max(0, end - start));
  }
  return undefined;
}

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
          <button
            type="button"
            className="rail-row-more"
            data-chat-tree-more=""
            aria-expanded={open}
            onClick={() => controls.toggleTasks(owner)}
          >
            {open
              ? "Show fewer"
              : `Show ${leaves.hidden} earlier ${leaves.hidden === 1 ? "task" : "tasks"}`}
          </button>
        </li>
      )}
    </>
  );
}

const leavesFor = (owner: string, controls: TreeControls): OwnerLeaves =>
  leavesOf(controls.groups.get(owner), {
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
  const detail = approval
    ? "Approval needed"
    : needsApproval
      ? "Approval needed in this branch"
      : outcome[agent.status];
  const clock = agentDuration(agent, controls.now);
  const review = approval || needsApproval;
  return (
    <li>
      <ContextMenuTarget
        label={`${agent.title} actions`}
        ring="row"
        selected={controls.selected === agent.id}
        menu={() => (
          <SubAgentRows
            running={agent.status === "running"}
            needsApproval={approval}
            linkedTickets={agent.linked_tickets}
            onOpenTicket={controls.openTicket ?? undefined}
            finalResponse={controls.finalResponse(agent.id)}
            actions={controls.actions}
            onShow={() => controls.select(agent.id)}
            onApproval={() => controls.select(agent.id)}
          />
        )}
      >
        <button
          type="button"
          className="rail-row"
          data-rail-settled={(!liveWork && !approval) || undefined}
          aria-current={controls.selected === agent.id || undefined}
          aria-label={`${agent.title}, ${detail}`}
          data-sub-agent={`tree:${agent.id}`}
          data-chat-tree-select="agent"
          onClick={() => controls.select(agent.id)}
        >
          <span className="rail-row-icon" aria-hidden="true">
            {review ? (
              <StatusDot tone="attention" size={6} />
            ) : agent.status === "running" ? (
              <LoaderCircle className="chat-spin" aria-hidden />
            ) : agent.status === "completed" ? (
              <Check aria-hidden />
            ) : (
              <Bot aria-hidden />
            )}
          </span>
          <span className="rail-row-label truncate">{agent.title}</span>
          {review ? (
            <span className="rail-row-review">Review</span>
          ) : agent.status === "failed" ||
            agent.status === "stopped" ||
            agent.status === "lost" ? (
            <span className="rail-row-meta" data-outcome="">
              {outcome[agent.status]}
            </span>
          ) : clock ? (
            <span className="rail-row-meta" data-clock="">
              {clock}
            </span>
          ) : (
            <span className="rail-row-meta">{outcome[agent.status]}</span>
          )}
        </button>
      </ContextMenuTarget>
      {hasContent && (
        <ul
          id={listId}
          className="rail-sublist"
          data-flat={depth >= 2 || undefined}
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
  const target = (event.target as HTMLElement).closest<HTMLButtonElement>(
    "[data-chat-tree-select]",
  );
  const rows = [
    ...event.currentTarget.querySelectorAll<HTMLButtonElement>(
      "[data-chat-tree-select]",
    ),
  ];
  const at = target ? rows.indexOf(target) : -1;
  const next =
    at === -1 ? undefined : rows[at + (event.key === "ArrowDown" ? 1 : -1)];
  if (!next) return;
  event.preventDefault();
  next.focus();
}

/** The sub-agents in tree order, flat, for the Tasks filter's owner labels. */
const flatten = (branches: readonly AgentBranch[]): AgentBranch[] =>
  branches.flatMap((branch) => [branch, ...flatten(branch.children)]);

/**
 * The Chat's Activity: Main Chat, its sub-agents, and the background tasks each
 * one started, on one unbroken 16px icon axis.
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
  const openTicket = useContext(TicketNavigation);
  const { showEarlier, filter, earlierTasks } = state;
  const groups = tasksByOwner(
    chat.background_tasks,
    new Set(chat.sub_agents.map((agent) => agent.id)),
  );
  const now = useNow(
    chat.background_tasks.some((task) => task.state === "running") ||
      chat.sub_agents.some((agent) => agent.status === "running"),
  );
  const controls: TreeControls = {
    selected,
    filter,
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
    openTicket,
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
  const bodyId = useId();
  const ownerKey = mainObjectKey("chat", chat.id);
  const [open, setOpenState] = useState(
    () => readDetailsSectionOpen(ownerKey, "Activity") ?? true,
  );
  const setOpen = (next: boolean) => {
    writeDetailsSectionOpen(ownerKey, "Activity", next);
    setOpenState(next);
  };
  const working = chat.activity === "working";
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
    <section className="rail-section" data-chat-rail="" aria-label="Activity">
      <div className="rail-section-head">
        <button
          type="button"
          className="rail-section-toggle"
          aria-label="Activity"
          aria-expanded={open}
          aria-controls={bodyId}
          onClick={() => setOpen(!open)}
        >
          <span>Activity</span>
          <ChevronDown
            size={14}
            className="rail-section-chevron"
            aria-hidden="true"
          />
        </button>
        {/* Design v4 shows the label alone; the filter only earns its place
            once there is something finished or in the background to filter. */}
        {(chat.background_tasks.length > 0 ||
          filter !== "all" ||
          branches.some((branch) => !branchHasLiveWork(branch, groups))) && (
          <RadioGroup.Root
            aria-label="Filter activity"
            className="rail-tabs-quiet"
            value={filter}
            onValueChange={(value) =>
              setState((current) => ({ ...current, filter: value as Filter }))
            }
          >
            {(
              [
                ["all", "All"],
                ["live", "Live"],
                ["tasks", "Tasks"],
              ] as const
            ).map(([value, label]) => (
              <RadioGroup.Item
                key={value}
                value={value}
                className="rail-tab-quiet"
              >
                {label}
              </RadioGroup.Item>
            ))}
          </RadioGroup.Root>
        )}
      </div>
      <div
        id={bodyId}
        className="rail-tree-body"
        hidden={!open}
        onKeyDown={moveInTree}
      >
        {filter === "tasks" ? (
          <ul className="rail-list">
            {owners.map(({ key, branch }) => (
              <li key={key}>
                <div className="rail-row rail-owner-row" data-static="">
                  <span className="rail-row-icon" aria-hidden="true">
                    {branch ? (
                      <Bot aria-hidden />
                    ) : (
                      <HarnessMark
                        harness={chat.harness.id}
                        {...(chat.harness.mark_id && {
                          markId: chat.harness.mark_id,
                        })}
                        name={chat.harness.name}
                        decorative
                      />
                    )}
                  </span>
                  <span className="rail-row-label truncate">
                    {branch ? branch.agent.title : "Main Chat"}
                  </span>
                  {branch && (
                    <span className="rail-row-meta" data-mono="">
                      L{branch.depth}
                    </span>
                  )}
                </div>
                <ul className="rail-sublist">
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
            <button
              type="button"
              className="rail-row"
              aria-current={selected === null || undefined}
              data-sub-agent="tree:main"
              data-chat-tree-select="main"
              onClick={() => select(null)}
            >
              <span className="rail-row-icon" aria-hidden="true">
                {working ? (
                  <LoaderCircle className="chat-spin" aria-hidden />
                ) : (
                  <HarnessMark
                    harness={chat.harness.id}
                    {...(chat.harness.mark_id && {
                      markId: chat.harness.mark_id,
                    })}
                    name={chat.harness.name}
                    decorative
                  />
                )}
              </span>
              <span className="rail-row-label truncate">Main Chat</span>
              {working && <span className="rail-row-meta">Working</span>}
            </button>
            <ul id={groupId} className="rail-list" data-live="">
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
                  <button
                    type="button"
                    className="rail-row-more"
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
                  </button>
                </li>
              )}
            </ul>
          </>
        )}
        {empty && <p className="rail-tree-empty">{empty}</p>}
      </div>
    </section>
  );
}
