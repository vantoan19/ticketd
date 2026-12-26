// @vitest-environment jsdom
import { useState } from "react";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import {
  ChatClientContext,
  type BackgroundTask,
} from "@/features/chats/client";
import {
  claudeTasks,
  antigravityTasks,
  codexTasks,
  type TaskFixture,
} from "@/features/chats/background-task-fixtures";
import type { OpenChatFile } from "@/features/chats/chat-file-tabs";
import { createMockChatClient } from "@/features/chats/mock-client";
import { agentBranches } from "@/features/chats/sub-agents";
import { SubAgentStrip } from "@/features/chats/SubAgentStrip";
import {
  SubAgentTree,
  type AgentTreeState,
} from "@/features/chats/SubAgentTree";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
afterEach(cleanup);

test("a sub-agent that asks a question waits for the person", () => {
  const base = claudeTasks();
  show({
    ...base,
    chat: {
      ...base.chat,
      items: [
        {
          id: "req-ask",
          kind: "request",
          request: "question",
          owner: base.chat.chat.sub_agents[0]!.id,
          title: "Which list?",
          options: [],
          free_text: true,
          state: "pending",
          at: new Date().toISOString(),
        },
      ],
    },
  });
  const row = leaf(/Check limiter test coverage.*needs reply/i);
  expect(row.querySelector('[data-tone="attention"]')).toBeTruthy();
});

test("a lone sub-agent that waits shows the amber dot, not work", () => {
  const agent = claudeTasks().chat.chat.sub_agents[0]!;
  render(
    <SubAgentStrip
      agents={[{ ...agent, status: "running" }]}
      waiting={new Map([[agent.id, "Needs reply"]])}
      onOpen={() => {}}
      onStop={() => {}}
      heldRef={{ current: null }}
    />,
  );
  const pill = screen.getByRole("button", { name: /, Needs reply/ });
  expect(pill.querySelector('[data-tone="attention"]')).toBeTruthy();
  expect(pill.querySelector('[data-slot="spinner"]')).toBeNull();
});

function Tree({
  fixture,
  openFile,
  tasks,
  agents = true,
  initialFilter = "all",
}: {
  fixture: TaskFixture;
  openFile: OpenChatFile;
  tasks?: BackgroundTask[];
  agents?: boolean;
  initialFilter?: AgentTreeState["filter"];
}) {
  const chat = {
    ...fixture.chat.chat,
    background_tasks: tasks ?? fixture.chat.chat.background_tasks,
    sub_agents: agents ? fixture.chat.chat.sub_agents : [],
  };
  const [state, setState] = useState<AgentTreeState>({
    filter: initialFilter,
    showEarlier: false,
    earlierTasks: new Set(),
  });
  return (
    <SubAgentTree
      chat={chat}
      branches={
        agentBranches(chat.sub_agents, fixture.chat.items ?? []).branches
      }
      selected={null}
      select={() => {}}
      openFile={openFile}
      state={state}
      setState={setState}
    />
  );
}

function show(
  fixture: TaskFixture,
  props: Partial<Parameters<typeof Tree>[0]> = {},
) {
  const client = createMockChatClient({ chats: [fixture.chat] });
  const openFile = vi.fn<OpenChatFile>();
  render(
    <ChatClientContext value={client}>
      <Tree fixture={fixture} openFile={openFile} {...props} />
    </ChatClientContext>,
  );
  return {
    client,
    openFile,
    region: within(screen.getByRole("region", { name: "Activity" })),
  };
}

const filter = (name: string) => screen.getByRole("radio", { name });
const leaf = (name: RegExp) => screen.getByRole("button", { name });

test("the section header is quiet without count pills, uses borderless radio links, and lists tasks on the rail axis", () => {
  const { region } = show(claudeTasks());
  expect(region.getByText("Activity").textContent).toBe("Activity");
  const radios = region.getByRole("radiogroup", { name: "Filter activity" });
  expect(
    within(radios)
      .getAllByRole("radio")
      .map((radio) => radio.textContent?.trim()),
  ).toEqual(["All", "Live", "Tasks"]);
  expect(radios.className).toContain("rail-tabs-quiet");
  expect(leaf(/^Shell Run the API tests, running, 2m/).className).toContain(
    "rail-row",
  );
  expect(
    leaf(/^Shell Run the API tests, running, 2m/).closest("ul"),
  ).toBeTruthy();
  expect(leaf(/^Shell Run the API tests, running, 2m/)).toBeTruthy();
  expect(leaf(/^Monitor Watch the deploy log, monitoring$/)).toBeTruthy();
  expect(
    leaf(/^Long-running Dev server on port 3000, monitoring$/),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: /^\d+ finished$/ }));
  expect(leaf(/^Shell Lint the API, failed$/).textContent).toContain("Failed");
  expect(leaf(/^Shell Seed the test database, stopped$/).textContent).toContain(
    "Stopped",
  );
  expect(leaf(/^Shell Rebuild the index, contact lost$/).textContent).toContain(
    "Contact lost",
  );
  expect(leaf(/^Shell Build the docs, completed$/).textContent).toContain(
    "50s",
  );
  // A persistent monitor reads Monitoring and does not spin; a finite task spins.
  expect(leaf(/^Monitor Watch/).textContent).toContain("Monitoring");
  expect(leaf(/^Monitor Watch/).querySelector(".ui-spin")).toBeNull();
  expect(
    leaf(/^Shell Run the API tests/).querySelector(".ui-spin"),
  ).toBeTruthy();
});

test("running work comes first in the order it started, then finished behind one line", () => {
  show(claudeTasks());
  expect(
    screen.queryByRole("button", { name: /^Shell Build the docs/ }),
  ).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: /^\d+ finished$/ }));
  const names = screen
    .getAllByRole("button", {
      name: /^(Shell|Monitor|Long-running|MCP task|Workflow|Background task)|Check|Main Chat/,
    })
    .map((button) => button.getAttribute("aria-label") ?? button.textContent);
  const at = (text: RegExp) => names.findIndex((name) => text.test(name ?? ""));
  expect(at(/Watch the deploy log/)).toBeLessThan(at(/Run the API tests/));
  expect(at(/Run the API tests/)).toBeLessThan(at(/Build the docs/));
  expect(at(/Dev server on port 3000/)).toBeLessThan(at(/Build the docs/));
});

test("the Main Chat lists eight running rows, then offers the rest", () => {
  const base = claudeTasks();
  const running: BackgroundTask[] = Array.from({ length: 11 }, (_, index) => ({
    ...base.chat.chat.background_tasks[0]!,
    id: `run-${index}`,
    title: `Running job ${index + 1}`,
    state: "running",
    started_at: new Date(1_700_000_000_000 + index * 1000).toISOString(),
  }));
  show(base, { tasks: running, agents: false });
  const rows = () =>
    screen.queryAllByRole("button", { name: /^Shell Running job/ });
  expect(rows()).toHaveLength(8);
  fireEvent.click(screen.getByRole("button", { name: "Show 3 more running" }));
  expect(rows()).toHaveLength(11);
  expect(document.activeElement).toBe(rows()[8]);
});

test("a finished sub-agent that owns a running task stays out of the finished line", () => {
  const base = claudeTasks();
  const first = base.chat.chat.sub_agents[0]!;
  const agents = Array.from({ length: 7 }, (_, index) => ({
    ...first,
    id: `done-agent-${index}`,
    title: `Finished agent ${index}`,
    status: "completed" as const,
    started_at: new Date(1_700_000_000_000 + index * 1000).toISOString(),
    ended_at: new Date(1_700_000_100_000 + index * 1000).toISOString(),
  }));
  const owned: BackgroundTask = {
    ...base.chat.chat.background_tasks[0]!,
    id: "oldest-owns",
    owner: "done-agent-0",
    state: "running",
    title: "Old agent's server",
  };
  const fixture = {
    ...base,
    chat: {
      ...base.chat,
      chat: {
        ...base.chat.chat,
        sub_agents: agents,
        background_tasks: [owned],
      },
    },
  };
  show(fixture, { tasks: [owned] });
  expect(screen.getByText("Finished agent 0")).toBeTruthy();
  // The finished agents fold into one line.
  expect(screen.getByRole("button", { name: "6 finished" })).toBeTruthy();
});

test("Live keeps running work, Tasks lists owners with their tasks", () => {
  show(claudeTasks());
  fireEvent.click(filter("Live"));
  expect(leaf(/^Shell Run the API tests/)).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: /^Shell Build the docs/ }),
  ).toBeNull();
  expect(screen.queryByRole("button", { name: /\d+ finished/ })).toBeNull();
  fireEvent.click(filter("Tasks"));
  expect(screen.getByText("Main Chat")).toBeTruthy();
  expect(screen.getByText("L1")).toBeTruthy();
  expect(leaf(/^MCP task Index the repository, running/)).toBeTruthy();
  expect(leaf(/^Shell Build the docs/)).toBeTruthy();
});

test("Live with nothing running says so", () => {
  const base = claudeTasks();
  const settled = base.chat.chat.background_tasks.filter(
    (task) => task.state !== "running",
  );
  // Keep more than 8 total rows so the All / Live / Tasks filter bar renders.
  const extras: BackgroundTask[] = [0, 1].map((index) => ({
    ...settled[0]!,
    id: `bt-settled-${index}`,
    title: `Finished check ${index + 1}`,
  }));
  show(base, {
    agents: false,
    tasks: [...settled, ...extras],
  });
  fireEvent.click(filter("Live"));
  expect(screen.getByText("Nothing running.")).toBeTruthy();
});

test("a stoppable running task offers Stop, which stops that one task", async () => {
  const { client } = show(claudeTasks());
  const stop = vi.spyOn(client, "stopBackgroundTask");
  expect(
    screen.queryByRole("button", { name: "Stop Build the docs" }),
  ).toBeNull();
  expect(
    screen.queryByRole("button", { name: "Stop Rebuild the index" }),
  ).toBeNull();
  fireEvent.click(
    screen.getByRole("button", { name: "Stop Run the API tests" }),
  );
  expect(stop).toHaveBeenCalledExactlyOnceWith("c-bg-claude", "bt-run");
  await expect(stop.mock.results[0]!.value).resolves.toBeUndefined();
});

test("Antigravity rows have no Stop and explain in a tooltip", async () => {
  show(antigravityTasks(), { agents: false });
  const row = leaf(/^Shell npm run build, running/);
  expect(screen.queryByRole("button", { name: /^Stop/ })).toBeNull();
  await userEvent.hover(row);
  expect(
    (await screen.findAllByText(/Antigravity can't stop one background task/))
      .length,
  ).toBeGreaterThan(0);
  // The command is the title: shown in the command face.
  expect(row.querySelector("[data-command]")).toBeTruthy();
});

test("Codex offers Stop and keeps the command as the title", () => {
  show(codexTasks(), { agents: false });
  expect(
    screen.getByRole("button", { name: "Stop cargo test -p api" }),
  ).toBeTruthy();
});

test("clicking a leaf opens its log tab", () => {
  const { openFile } = show(claudeTasks());
  fireEvent.click(leaf(/^Shell Lint the API/));
  expect(openFile).toHaveBeenCalledExactlyOnceWith(
    { kind: "background-task", taskId: "bt-failed", title: "Lint the API" },
    expect.any(HTMLElement),
  );
});

test("arrow keys move between rows, task leaves included", () => {
  show(claudeTasks());
  const rows = [
    ...document.querySelectorAll<HTMLElement>("[data-chat-tree-select]"),
  ];
  rows[0]!.focus();
  fireEvent.keyDown(rows[0]!, { key: "ArrowDown" });
  expect(document.activeElement).toBe(rows[1]);
  expect(rows[1]!.getAttribute("data-chat-tree-select")).toBe("task");
});

test("waiting sub-agents render StatusDot attention and quiet Review ink using sub-agent terminology", () => {
  const base = claudeTasks();
  const waitingItem = {
    id: "req-wait",
    kind: "request" as const,
    request: "approval" as const,
    turn_id: "t1",
    owner: base.chat.chat.sub_agents[0]!.id,
    title: "Needs approval",
    options: [{ id: "allow", label: "Allow" }],
    free_text: false,
    state: "pending" as const,
    at: new Date().toISOString(),
  };
  const fixture: TaskFixture = {
    ...base,
    chat: {
      ...base.chat,
      items: [...(base.chat.items ?? []), waitingItem],
    },
  };
  show(fixture);
  const waitingRow = leaf(/Check limiter test coverage.*approval needed/i);
  expect(waitingRow.querySelector('[data-tone="attention"]')).toBeTruthy();
  expect(within(waitingRow).getByText("Review")).toBeTruthy();
  expect(
    screen.getByRole("region", { name: "Activity" }).textContent,
  ).not.toMatch(/\bworker\b/i);
});

test("flattens nested branch lists from depth 2 onward and marks Tasks owner rows static", async () => {
  const user = userEvent.setup();
  const base = claudeTasks();
  const template = base.chat.chat.sub_agents[0]!;
  const nested = [
    { ...template, id: "l1", title: "Root investigator", parent: null },
    { ...template, id: "l2", title: "Child investigator", parent: "l1" },
    { ...template, id: "l3", title: "Grandchild investigator", parent: "l2" },
  ];
  const nestedChat = {
    ...base.chat.chat,
    sub_agents: nested,
  };
  const openFile = vi.fn<OpenChatFile>();
  function NestedTree() {
    const [state, setState] = useState<AgentTreeState>({
      filter: "all",
      showEarlier: false,
      earlierTasks: new Set(),
    });
    return (
      <SubAgentTree
        chat={nestedChat}
        branches={agentBranches(nestedChat.sub_agents, []).branches}
        selected={null}
        select={() => {}}
        openFile={openFile}
        state={state}
        setState={setState}
      />
    );
  }
  render(
    <ChatClientContext value={createMockChatClient({ chats: [base.chat] })}>
      <NestedTree />
    </ChatClientContext>,
  );

  const l1List = leaf(/^Root investigator/)
    .closest("li")
    ?.querySelector("ul");
  const l2List = leaf(/^Child investigator/)
    .closest("li")
    ?.querySelector("ul");
  expect(l1List?.hasAttribute("data-flat")).toBe(false);
  expect(l2List?.hasAttribute("data-flat")).toBe(true);

  await user.click(filter("Tasks"));
  const activity = within(screen.getByRole("region", { name: "Activity" }));
  const ownerRow = activity.getByText("Main Chat").closest("[data-static]");
  expect(ownerRow).toBeTruthy();
});

test("shows All / Live / Tasks only with more than 8 rows or an active filter", () => {
  const base = claudeTasks();
  const sixTasks = base.chat.chat.background_tasks.slice(0, 6);
  const sevenTasks = base.chat.chat.background_tasks.slice(0, 7);

  // 1 Main Chat + 1 sub-agent + 6 tasks = 8 rows: filter bar stays hidden.
  const eight = show(base, { tasks: sixTasks });
  expect(
    eight.region.queryByRole("radiogroup", { name: "Filter activity" }),
  ).toBeNull();
  cleanup();

  // 1 Main Chat + 1 sub-agent + 7 tasks = 9 rows: filter bar appears.
  const nine = show(base, { tasks: sevenTasks });
  expect(
    nine.region.getByRole("radiogroup", { name: "Filter activity" }),
  ).toBeTruthy();
  cleanup();

  // Even with <= 8 rows, an active non-"all" filter keeps the bar visible.
  const active = show(codexTasks(), { initialFilter: "tasks" });
  expect(
    active.region.getByRole("radiogroup", { name: "Filter activity" }),
  ).toBeTruthy();
});
