import type { BackgroundTask } from "@/features/chats/client";
import type { MockChat } from "@/features/chats/mock-client";
import {
  chatWith,
  DEMO,
  type FixtureHarness,
} from "@/features/chats/sub-agent-fixtures";

/**
 * Chats with background tasks in every state the interface shows, built as the host
 * will send them (see `bg-tasks/contract.md`). They seed the mock client in tests and
 * in the design harness. `outputs` is the log text of each task, by task id.
 */

const MIN = 60_000;
const SEC = 1000;
const ago = (now: number, ms: number) => new Date(now - ms).toISOString();

export type TaskFixture = { chat: MockChat; outputs: Record<string, string> };

type Sources = Pick<BackgroundTask, "stoppable" | "output_source">;

/** What each harness lets the view offer of a running task. */
const OFFERS: Record<FixtureHarness, Sources> = {
  "claude-code": { stoppable: true, output_source: "file" },
  codex: { stoppable: true, output_source: "rpc" },
  antigravity: { stoppable: false, output_source: "rpc" },
};

function build(
  harness: FixtureHarness,
  id: string,
  now: number,
  tasks: (offer: Sources) => BackgroundTask[],
  outputs: Record<string, string>,
  activity: "idle" | "working" = "idle",
): TaskFixture {
  const offer = OFFERS[harness];
  const background_tasks = tasks(offer).map((task) => ({
    ...task,
    // Only a running task can be stopped, and only where the harness allows it.
    stoppable: task.state === "running" && offer.stoppable,
    output_source:
      task.output_available === false ? ("none" as const) : offer.output_source,
    ...(harness === "claude-code" &&
      task.output_available !== false && {
        output_file: `/private/tmp/claude-501/…/tasks/${task.id}.output`,
      }),
  }));
  const chat = chatWith({
    id,
    title: "Run the checks in the background",
    harness,
    now,
    chat: { activity },
    agents: [
      {
        inTurn: "t1",
        record: { ...DEMO.tests },
        runs: [{ status: "running", startedAgo: 5 * MIN }],
      },
    ],
    main: () => [],
  });
  return {
    chat: { ...chat, chat: { ...chat.chat, background_tasks } },
    outputs: Object.fromEntries(
      Object.entries(outputs).map(([task, text]) => [`${id}/${task}`, text]),
    ),
  };
}

const task = (
  now: number,
  id: string,
  over: Partial<BackgroundTask> &
    Pick<BackgroundTask, "kind" | "state" | "title"> & { startedAgo: number },
): BackgroundTask => {
  const { startedAgo, ...rest } = over;
  return {
    id,
    native_id: `native-${id}`,
    started_at: ago(now, startedAgo),
    stoppable: false,
    output_available: true,
    output_source: "none",
    ...rest,
  };
};

const TEST_LOG =
  "> vitest run\n RUN  v3.2.4\n ✓ src/api/rate-limit.test.ts (12 tests) 1.2s\n";

/** Claude Code: every state, a sub-agent's task, a persistent monitor and a long-running process. */
export function claudeTasks(now = Date.now()): TaskFixture {
  const t = (id: string, over: Parameters<typeof task>[2]) =>
    task(now, id, over);
  return build(
    "claude-code",
    "c-bg-claude",
    now,
    () => [
      t("bt-run", {
        kind: "command",
        state: "running",
        title: "Run the API tests",
        command: "npm test -- --watch=false",
        startedAgo: 2 * MIN,
        tool_id: "tool-bt-run",
        summary: "12 of 40 tests",
      }),
      t("bt-done", {
        kind: "command",
        state: "completed",
        title: "Build the docs",
        command: "npm run docs:build",
        startedAgo: 9 * MIN,
        ended_at: ago(now, 8 * MIN),
        elapsed_ms: 50 * SEC,
      }),
      t("bt-failed", {
        kind: "command",
        state: "failed",
        title: "Lint the API",
        command: "npm run lint",
        startedAgo: 7 * MIN,
        ended_at: ago(now, 6 * MIN),
        summary: "Exited with code 1",
        exit_code: 1,
      }),
      t("bt-stopped", {
        kind: "command",
        state: "stopped",
        stopped_by: "person",
        title: "Seed the test database",
        command: "npm run db:seed",
        startedAgo: 6 * MIN,
        ended_at: ago(now, 5 * MIN),
      }),
      t("bt-lost", {
        kind: "command",
        state: "lost",
        title: "Rebuild the index",
        command: "npm run index",
        startedAgo: 30 * MIN,
        ended_at: ago(now, 20 * MIN),
      }),
      t("bt-monitor", {
        kind: "monitor",
        state: "running",
        title: "Watch the deploy log",
        command: "tail -f deploy.log",
        startedAgo: 4 * MIN,
      }),
      t("bt-daemon", {
        kind: "daemon",
        state: "running",
        title: "Dev server on port 3000",
        command: "npm run dev",
        startedAgo: 12 * MIN,
      }),
      t("bt-mcp", {
        kind: "mcp_task",
        state: "running",
        title: "Index the repository",
        owner: DEMO.tests.id,
        startedAgo: 3 * MIN,
      }),
      t("bt-other", {
        kind: "other",
        state: "completed",
        title: "Background step",
        startedAgo: 10 * MIN,
        ended_at: ago(now, 9 * MIN),
        output_available: false,
      }),
      t("bt-workflow", {
        kind: "workflow",
        state: "completed",
        title: "Release checklist",
        owner: DEMO.tests.id,
        startedAgo: 8 * MIN,
        ended_at: ago(now, 7 * MIN),
        output_available: false,
      }),
    ],
    {
      "bt-run": TEST_LOG,
      "bt-done": "docs built in 50s\n",
      "bt-failed": "error: 3 problems\n",
    },
  );
}

/** Codex: the output streams over RPC and one terminal can be stopped. */
export function codexTasks(now = Date.now()): TaskFixture {
  return build(
    "codex",
    "c-bg-codex",
    now,
    () => [
      task(now, "bt-cx-run", {
        kind: "command",
        state: "running",
        title: "cargo test -p api",
        command: "cargo test -p api",
        startedAgo: 90 * SEC,
      }),
      task(now, "bt-cx-done", {
        kind: "command",
        state: "completed",
        title: "cargo fmt --check",
        command: "cargo fmt --check",
        startedAgo: 5 * MIN,
        ended_at: ago(now, 4 * MIN),
        exit_code: 0,
        owner: DEMO.tests.id,
      }),
    ],
    { "bt-cx-run": "running 14 tests\n", "bt-cx-done": "" },
  );
}

/** Antigravity: output streams but a task cannot be stopped alone: Stop is not offered. */
export function antigravityTasks(now = Date.now()): TaskFixture {
  return build(
    "antigravity",
    "c-bg-antigravity",
    now,
    () => [
      task(now, "bt-ag-run", {
        kind: "command",
        state: "running",
        title: "npm run build",
        command: "npm run build",
        startedAgo: 2 * MIN,
      }),
    ],
    { "bt-ag-run": "vite v6 building for production...\n" },
  );
}

export function backgroundTaskFixtures(now = Date.now()) {
  return {
    claude: claudeTasks(now),
    codex: codexTasks(now),
    antigravity: antigravityTasks(now),
  };
}
