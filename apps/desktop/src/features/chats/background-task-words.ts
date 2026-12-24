import {
  Activity,
  Plug,
  Server,
  Terminal,
  Workflow,
} from "@/features/chats/icons";
import type { BackgroundTask, BackgroundTaskKind } from "./client";

/** Kinds that stay up until stopped: they read "Monitoring", never "Running". */
export function isPersistent(task: Pick<BackgroundTask, "kind">) {
  return task.kind === "monitor" || task.kind === "daemon";
}

/** "Running", "Monitoring", "Completed", "Failed", "Stopped", "Contact lost". */
export function taskState(task: BackgroundTask): string {
  switch (task.state) {
    case "running":
      return isPersistent(task) ? "Monitoring" : "Running";
    case "completed":
      return "Completed";
    case "failed":
      return "Failed";
    case "stopped":
      return "Stopped";
    case "lost":
      return "Contact lost";
  }
}

/** An outcome that went wrong or was cut short reads in medium weight. */
export const isOutcome = (task: BackgroundTask) =>
  task.state === "failed" || task.state === "stopped" || task.state === "lost";

export const KIND_WORDS: Record<BackgroundTaskKind, string> = {
  command: "Shell",
  monitor: "Monitor",
  mcp_task: "MCP task",
  workflow: "Workflow",
  daemon: "Long-running",
  other: "Task",
};

export const KIND_ICONS = {
  command: Terminal,
  monitor: Activity,
  mcp_task: Plug,
  workflow: Workflow,
  daemon: Server,
  other: Terminal,
} satisfies Record<BackgroundTaskKind, typeof Terminal>;

/** Milliseconds a task ran: the host's figure once it ended, else since it started. */
export function taskElapsed(task: BackgroundTask, now: number): number | null {
  if (task.state === "running") {
    const started = Date.parse(task.started_at);
    return Number.isNaN(started) ? null : Math.max(0, now - started);
  }
  if (task.state === "completed") return task.elapsed_ms ?? null;
  return null;
}

/** Only a task that finishes shows a clock; a persistent one just monitors. */
export const showsClock = (task: BackgroundTask) =>
  (task.state === "running" && !isPersistent(task)) ||
  task.state === "completed";
