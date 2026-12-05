import type {
  BackgroundTask,
  BackgroundTaskKind,
} from "@/features/chats/client";
import { duration } from "@/features/chats/model";
import type { AgentBranch } from "@/features/chats/sub-agents";

/** Finished tasks an owner lists before `Show N earlier tasks`. */
export const FINISHED_TASK_CAP = 5;

/** The tree's key for the tasks the Main Chat started. */
export const MAIN_OWNER = "main";

/** The words a person reads for each kind (decision 11). */
export const KIND_WORDS: Record<BackgroundTaskKind, string> = {
  command: "Shell",
  monitor: "Monitor",
  mcp_task: "MCP task",
  workflow: "Workflow",
  daemon: "Long-running",
  other: "Background task",
};

/** A monitor or long-running process runs as long as the Chat does. */
export const isPersistent = (task: BackgroundTask) =>
  task.kind === "monitor" || task.kind === "daemon";

const OUTCOMES: Partial<Record<BackgroundTask["state"], string>> = {
  failed: "Failed",
  stopped: "Stopped",
  lost: "Contact lost",
};
export const outcomeWord = (task: BackgroundTask) => OUTCOMES[task.state];

/** Tasks by owner key: a sub-agent's id, or `MAIN_OWNER` (also for an unknown owner). */
export function tasksByOwner(
  tasks: readonly BackgroundTask[],
  agentIds: ReadonlySet<string>,
) {
  const groups = new Map<string, BackgroundTask[]>();
  for (const task of tasks) {
    const key =
      task.owner && agentIds.has(task.owner) ? task.owner : MAIN_OWNER;
    groups.set(key, [...(groups.get(key) ?? []), task]);
  }
  return groups;
}

export type OwnerLeaves = {
  shown: BackgroundTask[];
  /** Finished tasks the cap holds back. */
  hidden: number;
  /** More than the cap finished: the list can fold again. */
  foldable: boolean;
};

/** Running first (oldest first), then the latest finished ones, capped. */
export function leavesOf(
  tasks: readonly BackgroundTask[] | undefined,
  options: { liveOnly: boolean; expanded: boolean },
): OwnerLeaves {
  const own = tasks ?? [];
  // Finite tasks first, then the monitors and long-running processes that stay.
  const running = own
    .filter((task) => task.state === "running")
    .sort(
      (a, b) =>
        Number(isPersistent(a)) - Number(isPersistent(b)) ||
        a.started_at.localeCompare(b.started_at),
    );
  if (options.liveOnly) return { shown: running, hidden: 0, foldable: false };
  const finished = own
    .filter((task) => task.state !== "running")
    .sort((a, b) =>
      (b.ended_at ?? b.started_at).localeCompare(a.ended_at ?? a.started_at),
    );
  const capped = !options.expanded && finished.length > FINISHED_TASK_CAP;
  return {
    shown: [
      ...running,
      ...(capped ? finished.slice(0, FINISHED_TASK_CAP) : finished),
    ],
    hidden: capped ? finished.length - FINISHED_TASK_CAP : 0,
    foldable: finished.length > FINISHED_TASK_CAP,
  };
}

/** Running work in this branch: the agent, its tasks, or anything below it. */
export function branchHasLiveWork(
  branch: AgentBranch,
  groups: ReadonlyMap<string, BackgroundTask[]>,
): boolean {
  return (
    branch.live ||
    branch.needsApproval ||
    !!groups.get(branch.agent.id)?.some((task) => task.state === "running") ||
    branch.children.some((child) => branchHasLiveWork(child, groups))
  );
}

/** "1m 4s" for a running or completed task; undefined while a persistent monitor runs. */
export function taskClock(task: BackgroundTask, now: number) {
  if (task.state === "running")
    return duration(Math.max(0, now - Date.parse(task.started_at)));
  if (task.state !== "completed") return undefined;
  const ms =
    task.elapsed_ms ??
    (task.ended_at
      ? Date.parse(task.ended_at) - Date.parse(task.started_at)
      : 0);
  return duration(Math.max(0, ms));
}
