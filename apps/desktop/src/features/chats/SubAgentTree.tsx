import {
  useContext,
  useId,
  useState,
  type Dispatch,
  type KeyboardEvent,
  type SetStateAction,
} from "react";
import { flushSync } from "react-dom";
import { Bot, Check, ChevronDown, ChevronRight } from "@/lib/icons";
import { Spinner } from "@/components/ui/spinner";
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
  /** The "N finished" line is open. */
  showEarlier: boolean;
  /** All running rows are shown, not the first few. */
  moreRunning?: boolean;
  /** Owners whose finished tasks are all shown, not the latest few. */
  earlierTasks: ReadonlySet<string>;
};

type TreeControls = {
  selected: string | null;
  filter: Filter;
  groups: ReadonlyMap<string, BackgroundTask[]>;
  /** Parts held while the pointer or the focus is in the tree. */
  held: ReadonlyMap<string, Part> | null;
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

/** Running rows the Main Chat lists before "Show N more running". */
const RUNNING_CAP = 8;

/** Where a row stands: needs you, running, failed or lost, finished. */
type Part = 0 | 1 | 2 | 3;

type Entry = { key: string; part: Part; started: string; ended: string } & (
  | { branch: AgentBranch; task?: never }
  | { task: BackgroundTask; branch?: never }
);

const endedPart = (state: BackgroundTask["state"] | SubAgent["status"]) =>
  state === "failed" || state === "lost" ? 2 : 3;

function branchContains(branch: AgentBranch, id: string): boolean {
  return (
    branch.agent.id === id ||
    branch.children.some((child) => branchContains(child, id))
  );
}

/**
 * One owner's sub-agents and tasks in one order: what needs you, what runs (in
 * the order it started), what failed or was lost, then what finished, the newest
 * first.
 */
function entriesOf(
  owner: string,
  children: readonly AgentBranch[],
  groups: ReadonlyMap<string, BackgroundTask[]>,
  held: ReadonlyMap<string, Part> | null,
): Entry[] {
  const agents = children.map((branch): Entry => {
    const { agent } = branch;
    const part: Part =
      branch.needsApproval || branch.needsReply
        ? 0
        : branchHasLiveWork(branch, groups)
          ? 1
          : endedPart(agent.status);
    return {
      key: agent.id,
      branch,
      part,
      started: agent.started_at,
      ended: agent.ended_at ?? agent.started_at,
    };
  });
  const tasks = (groups.get(owner) ?? []).map((task): Entry => ({
    key: task.id,
    task,
    part: task.state === "running" ? 1 : endedPart(task.state),
    started: task.started_at,
    ended: task.ended_at ?? task.started_at,
  }));
  return [...tasks, ...agents]
    .map((entry) => ({ ...entry, part: held?.get(entry.key) ?? entry.part }))
    .sort(
      (a, b) =>
        a.part - b.part ||
        (a.part < 2
          ? a.started.localeCompare(b.started)
          : b.ended.localeCompare(a.ended)),
    );
}

/** Every row's part, for holding rows in place. */
function partsOf(
  owner: string,
  children: readonly AgentBranch[],
  groups: ReadonlyMap<string, BackgroundTask[]>,
): [string, Part][] {
  return entriesOf(owner, children, groups, null).flatMap((entry) => [
    [entry.key, entry.part] as [string, Part],
    ...(entry.branch ? partsOf(entry.key, entry.branch.children, groups) : []),
  ]);
}

function Row({ entry, controls }: { entry: Entry; controls: TreeControls }) {
  return entry.branch ? (
    <Branch branch={entry.branch} controls={controls} />
  ) : (
    <TaskLeaf
      chatId={controls.chatId}
      harness={controls.harness}
      task={entry.task}
      now={controls.now}
      openFile={controls.openFile}
    />
  );
}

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
  const { question, needsReply } = branch;
  const listId = useId();
  const entries = entriesOf(
    agent.id,
    children,
    controls.groups,
    controls.held,
  ).filter((entry) => controls.filter !== "live" || entry.part < 2);
  const liveWork = live || branchHasLiveWork(branch, controls.groups);
  const detail = approval
    ? "Approval needed"
    : question
      ? "Needs reply"
      : needsApproval
        ? "Approval needed in this branch"
        : needsReply
          ? "Needs reply in this branch"
          : outcome[agent.status];
  const clock = agentDuration(agent, controls.now);
  const review = needsApproval || needsReply;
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
          data-rail-settled={(!liveWork && !approval && !question) || undefined}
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
              <Spinner aria-hidden />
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
            <span
              className="rail-row-meta"
              data-outcome=""
              data-tone={agent.status === "failed" ? "error" : undefined}
            >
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
      {entries.length > 0 && (
        <ul
          id={listId}
          className="rail-sublist"
          data-flat={depth >= 2 || undefined}
          data-live={liveWork || undefined}
        >
          {entries.map((entry) => (
            <Row key={entry.key} entry={entry} controls={controls} />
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
  const [held, setHeld] = useState<ReadonlyMap<string, Part> | null>(null);
  const hold = () =>
    setHeld(
      (current) => current ?? new Map(partsOf(MAIN_OWNER, branches, groups)),
    );
  const controls: TreeControls = {
    selected,
    filter,
    groups,
    held,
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
  const entries = entriesOf(MAIN_OWNER, branches, groups, held);
  const running = entries.filter((entry) => entry.part === 1);
  const overflow = state.moreRunning
    ? []
    : running.slice(RUNNING_CAP).map((entry) => entry.key);
  const finished = entries.filter((entry) => entry.part === 3);
  const selectedInFinished =
    selected != null &&
    finished.some(
      (entry) => entry.branch && branchContains(entry.branch, selected),
    );
  const revealFinished = showEarlier || selectedInFinished;
  const shown = entries.filter(
    (entry) => entry.part < 3 && !overflow.includes(entry.key),
  );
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
        ? !entries.some((entry) => entry.part < 2) && "Nothing running."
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
        {/* Show the filter bar only once there are more than 8 Activity rows,
            or while a non-"all" filter is active so it can be cleared. */}
        {(1 + chat.sub_agents.length + chat.background_tasks.length > 8 ||
          filter !== "all") && (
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
        onPointerEnter={hold}
        onFocus={hold}
        onPointerLeave={(event) => {
          if (!event.currentTarget.contains(document.activeElement))
            setHeld(null);
        }}
        onBlur={(event) => {
          if (
            !event.currentTarget.contains(event.relatedTarget) &&
            !event.currentTarget.matches(":hover")
          )
            setHeld(null);
        }}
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
                  <Spinner aria-hidden />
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
              {shown
                .filter((entry) => entry.part < 2)
                .map((entry) => (
                  <Row key={entry.key} entry={entry} controls={controls} />
                ))}
              {overflow.length > 0 && (
                <li>
                  <button
                    type="button"
                    className="rail-row-more"
                    data-chat-tree-more=""
                    aria-expanded={false}
                    aria-controls={groupId}
                    onClick={(event) => {
                      // The button leaves, so the first row it revealed, which
                      // takes its place, takes the focus.
                      const item = event.currentTarget.parentElement!;
                      const list = item.parentElement!;
                      const at = [...list.children].indexOf(item);
                      flushSync(() =>
                        setState((current) => ({
                          ...current,
                          moreRunning: true,
                        })),
                      );
                      list.children[at]?.querySelector("button")?.focus();
                    }}
                  >
                    Show {overflow.length} more running
                  </button>
                </li>
              )}
              {filter === "all" &&
                shown
                  .filter((entry) => entry.part === 2)
                  .map((entry) => (
                    <Row key={entry.key} entry={entry} controls={controls} />
                  ))}
              {filter === "all" && finished.length > 0 && (
                <li>
                  <button
                    type="button"
                    className="rail-row-more"
                    data-chat-tree-more=""
                    aria-expanded={revealFinished}
                    aria-controls={groupId}
                    onClick={() =>
                      setState((current) => ({
                        ...current,
                        showEarlier: !current.showEarlier,
                      }))
                    }
                  >
                    {finished.length} finished
                    <ChevronRight className="chat-chevron" aria-hidden />
                  </button>
                </li>
              )}
              {filter === "all" &&
                revealFinished &&
                finished.map((entry) => (
                  <Row key={entry.key} entry={entry} controls={controls} />
                ))}
            </ul>
          </>
        )}
        {empty && <p className="rail-tree-empty">{empty}</p>}
      </div>
    </section>
  );
}
