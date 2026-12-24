import type {
  BackgroundTask,
  BackgroundTaskKind,
  ChatState,
  SubAgent,
} from "@/features/chats/client";
import {
  isPersistent,
  KIND_WORDS,
} from "@/features/chats/background-task-words";
import { duration } from "@/features/chats/model";

/**
 * Words and counts for a Chat's background tasks (spec T-UB609 decisions 4, 9,
 * 11 and 13). Product copy says "background task", never daemon, job or worker.
 */

/** The kind words, in the order a count lists them. */
const KINDS: readonly {
  kind: BackgroundTaskKind;
  word: string;
  one: string;
  many: string;
}[] = [
  { kind: "command", word: "Shell", one: "shell", many: "shells" },
  { kind: "monitor", word: "Monitor", one: "monitor", many: "monitors" },
  { kind: "mcp_task", word: "MCP task", one: "MCP task", many: "MCP tasks" },
  { kind: "workflow", word: "Workflow", one: "workflow", many: "workflows" },
  {
    kind: "daemon",
    word: "Long-running",
    one: "long-running",
    many: "long-running",
  },
  { kind: "other", word: "Task", one: "task", many: "tasks" },
];

/** "Shell", "Monitor", "Long-running": a task's kind as a word. */
export const kindWord = (kind: BackgroundTaskKind) =>
  KIND_WORDS[kind] ?? "Task";

/** The running tasks of a Chat. */
export const liveTasks = (chat: Pick<ChatState, "background_tasks">) =>
  chat.background_tasks.filter((task) => task.state === "running");

/**
 * A monitor or long-running task runs as long as the Chat does: it is never a
 * reason to wait, so it reads "Monitoring" with a still icon and no clock.
 */
export const isQuiet = isPersistent;

/** "2 shells · 1 monitor", by kind in a fixed order. */
export function kindCounts(tasks: readonly Pick<BackgroundTask, "kind">[]) {
  const kinds = KINDS.flatMap(({ kind, one, many }) => {
    const n = tasks.filter((task) => task.kind === kind).length;
    return n === 0 ? [] : [`${n} ${n === 1 ? one : many}`];
  });
  // Many kinds at once read as one number, not a list of kinds.
  return kinds.length > 2 ? tasksWords(tasks.length) : kinds.join(" · ");
}

/** How long a running task has gone, or nothing before a second. */
export function taskClock(task: BackgroundTask, now: number) {
  const elapsed = now - Date.parse(task.started_at);
  return elapsed >= 1000 ? duration(elapsed) : "";
}

export const tasksWords = (n: number) =>
  `${n} background ${n === 1 ? "task" : "tasks"}`;

/** Depth of a sub-agent in the parent tree: 0 for one the Main Chat started. */
export function agentDepth(agents: readonly SubAgent[], id: string) {
  let depth = 0;
  const seen = new Set<string>();
  for (
    let agent = agents.find((one) => one.id === id);
    agent?.parent && !seen.has(agent.id);
    agent = agents.find((one) => one.id === agent?.parent)
  ) {
    seen.add(agent.id);
    depth++;
  }
  return depth;
}

/** The task's own words: what it was asked to do, else its command. */
export const taskTitle = (task: BackgroundTask) =>
  task.title || task.command || "Background task";

/** A running task of a finite kind: the Chat reads Monitoring until it settles. */
export const holdsMonitoring = (task: Pick<BackgroundTask, "kind">) =>
  task.kind === "command" ||
  task.kind === "mcp_task" ||
  task.kind === "workflow";

/**
 * What the header's Chat details toggle carries while the details are hidden
 * (decision 9): a dot or spinner for the Chat's state and the live count.
 */
export type DetailsSignal = {
  signal: "attention" | "working" | "monitoring" | null;
  count: number;
  /** The toggle's tooltip and accessible state. */
  words: string;
};

/** Null while no background task runs: the toggle then keeps its sub-agent count. */
export function detailsSignal(
  chat: Pick<
    ChatState,
    "activity" | "background_tasks" | "sub_agents" | "turn_running"
  >,
  approvals: number,
): DetailsSignal | null {
  const tasks = liveTasks(chat);
  if (tasks.length === 0) return null;
  const agents = chat.sub_agents.filter(
    (agent) => agent.status === "running",
  ).length;
  const count = tasks.length + agents;
  const running = tasksWords(tasks.length);
  if (approvals > 0)
    return {
      signal: "attention",
      count,
      words: `Approval needed · ${count} running`,
    };
  if (chat.activity === "failed")
    return {
      signal: "attention",
      count,
      words: `Failed · ${running} still running`,
    };
  // An interrupted turn is not masked by its tasks, like a failed one (Rank: Failed).
  if (chat.activity === "interrupted")
    return {
      signal: "attention",
      count,
      words: `Interrupted · ${running} still running`,
    };
  if (chat.activity === "working" || chat.activity === "waiting")
    return { signal: "working", count, words: `Working · ${count} running` };
  if (tasks.some(holdsMonitoring))
    return {
      signal: "monitoring",
      count,
      words: `Monitoring · ${running} running`,
    };
  return { signal: null, count, words: `${running} running` };
}
