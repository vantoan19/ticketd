// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { BackgroundTaskBadge } from "./BackgroundTaskBadge";
import { BackgroundTaskStage } from "./BackgroundTaskStage";
import { ChatFileTabs } from "./ChatFileTabs";
import { StepRow } from "./Transcript";
import { ChatFilesContext } from "./files";
import { BackgroundTasksContext } from "./background-task-context";
import {
  antigravityTasks,
  claudeTasks,
  codexTasks,
  type TaskFixture,
} from "./background-task-fixtures";
import {
  ChatClientContext,
  type BackgroundTask,
  type BackgroundTaskOutput,
  type ChatClient,
} from "./client";
import { createMockChatClient } from "./mock-client";
import { createOwnerTabsRegistry } from "@/features/tabs/owner-tabs";

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const read = (over: Partial<BackgroundTaskOutput>): BackgroundTaskOutput => ({
  text: "",
  offset: 0,
  next_offset: 0,
  size: 0,
  truncated: false,
  complete: false,
  ...over,
});

function show(
  fixture: TaskFixture,
  taskId: string,
  overrides: Partial<ChatClient> = {},
) {
  const client = createMockChatClient({ chats: [fixture.chat] });
  for (const [key, text] of Object.entries(fixture.outputs))
    client.taskOutputs.set(key, text);
  const chat = fixture.chat.chat;
  const tasks = {
    tasks: chat.background_tasks,
    harness: chat.harness.name,
    owner: (id: string) =>
      chat.sub_agents.find((agent) => agent.id === id)?.title ?? null,
  };
  const merged = Object.assign(client, overrides);
  render(
    <ChatClientContext value={merged}>
      <BackgroundTasksContext value={tasks}>
        <BackgroundTaskStage chatId={chat.id} taskId={taskId} />
      </BackgroundTasksContext>
    </ChatClientContext>,
  );
  return client;
}

async function tick(ms = 0) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
}

test("a running task polls from where the last read ended and appends", async () => {
  const fixture = claudeTasks();
  const chatId = fixture.chat.chat.id;
  const output = vi
    .fn<ChatClient["backgroundTaskOutput"]>()
    .mockResolvedValueOnce(read({ text: "one\n", next_offset: 4, size: 4 }))
    .mockResolvedValueOnce(
      read({ text: "two\n", offset: 4, next_offset: 8, size: 8 }),
    )
    .mockResolvedValue(read({ text: "", offset: 8, next_offset: 8, size: 8 }));
  show(fixture, "bt-run", { backgroundTaskOutput: output });
  await tick();
  expect(output).toHaveBeenNthCalledWith(1, chatId, "bt-run", undefined);
  expect(screen.getByRole("region", { name: "Output" }).textContent).toContain(
    "one\n",
  );
  await tick(1000);
  expect(output).toHaveBeenNthCalledWith(2, chatId, "bt-run", 4);
  expect(screen.getByRole("region", { name: "Output" }).textContent).toContain(
    "one\ntwo\n",
  );
  expect(screen.getByText("Following output")).toBeTruthy();
});

test("polling stops once the output is complete and when the tab leaves", async () => {
  const output = vi
    .fn<ChatClient["backgroundTaskOutput"]>()
    .mockResolvedValueOnce(
      read({ text: "done\n", next_offset: 5, size: 5, complete: true }),
    );
  show(claudeTasks(), "bt-run", { backgroundTaskOutput: output });
  await tick(5000);
  expect(output).toHaveBeenCalledTimes(1);
  cleanup();
  const again = vi
    .fn<ChatClient["backgroundTaskOutput"]>()
    .mockResolvedValue(read({ text: "x", next_offset: 1, size: 1 }));
  show(claudeTasks(), "bt-run", { backgroundTaskOutput: again });
  await tick(2000);
  const calls = again.mock.calls.length;
  cleanup();
  await tick(5000);
  expect(again.mock.calls.length).toBe(calls);
});

test("a finished task reads its output once and does not poll", async () => {
  const output = vi
    .fn<ChatClient["backgroundTaskOutput"]>()
    .mockResolvedValue(read({ text: "docs built\n", next_offset: 11 }));
  show(claudeTasks(), "bt-done", { backgroundTaskOutput: output });
  await tick(5000);
  expect(output).toHaveBeenCalledTimes(1);
  expect(screen.getByText(/^Ended /)).toBeTruthy();
  expect(screen.queryByText("Following output")).toBeNull();
});

test("truncated output says earlier text was not kept, with what remains", async () => {
  const text = "a\nb\nc\n";
  show(claudeTasks(), "bt-run", {
    backgroundTaskOutput: vi
      .fn<ChatClient["backgroundTaskOutput"]>()
      .mockResolvedValue(
        read({
          text,
          offset: 900,
          next_offset: 906,
          size: 906,
          truncated: true,
        }),
      ),
  });
  await tick();
  expect(screen.getByText(/^Last 3 lines · /)).toBeTruthy();
  expect(screen.queryByText(/Earlier output not kept/)).toBeNull();
});

test("a Claude Code task names its source and can be stopped", async () => {
  const client = show(claudeTasks(), "bt-run");
  await tick();
  expect(
    screen.getByText("Read-only from the task’s output file"),
  ).toBeTruthy();
  expect(
    screen.getByText("Started by Main Chat", { exact: false }),
  ).toBeTruthy();
  const stop = vi.spyOn(client, "stopBackgroundTask");
  fireEvent.click(screen.getByRole("button", { name: "Stop task" }));
  expect(stop).toHaveBeenCalledWith("c-bg-claude", "bt-run");
});

test("Antigravity says it cannot stop one task and offers no Stop", async () => {
  show(antigravityTasks(), "bt-ag-run");
  await tick();
  expect(screen.queryByRole("button", { name: "Stop task" })).toBeNull();
  expect(
    screen.getByText("Antigravity can’t stop one background task."),
  ).toBeTruthy();
  expect(screen.getByText("Streamed by Antigravity")).toBeTruthy();
  // The footer names the call that holds the output, as the design draws it.
  expect(screen.getByText("execute call native-bt-ag-run")).toBeTruthy();
});

test("Codex streams over RPC and can be stopped", async () => {
  show(codexTasks(), "bt-cx-run");
  await tick();
  expect(screen.getByText("Streamed by Codex")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Stop task" })).toBeTruthy();
});

test("a Codex task's footer names its command and thread", async () => {
  const fixture = codexTasks();
  const task = fixture.chat.chat.background_tasks.find(
    (one) => one.id === "bt-cx-run",
  )!;
  task.native_id = "thread-7:item-3";
  show(fixture, "bt-cx-run");
  await tick();
  expect(screen.getByText("command item-3 · thread thread-7")).toBeTruthy();
});

test("the output pane follows new text until the reader scrolls up", async () => {
  const fixture = claudeTasks();
  const output = vi
    .fn<ChatClient["backgroundTaskOutput"]>()
    .mockResolvedValueOnce(read({ text: "one\n", next_offset: 4, size: 4 }))
    .mockResolvedValueOnce(
      read({ text: "two\n", offset: 4, next_offset: 8, size: 8 }),
    )
    .mockResolvedValue(read({ text: "", offset: 8, next_offset: 8, size: 8 }));
  const height = vi
    .spyOn(HTMLElement.prototype, "scrollHeight", "get")
    .mockReturnValue(500);
  const client = vi
    .spyOn(HTMLElement.prototype, "clientHeight", "get")
    .mockReturnValue(100);
  try {
    show(fixture, "bt-run", { backgroundTaskOutput: output });
    await tick();
    const out = screen.getByRole("region", { name: "Output" });
    expect(out.scrollTop).toBe(500);
    // Scrolled away from the end: following pauses and the text stays put.
    out.scrollTop = 100;
    fireEvent.scroll(out);
    expect(screen.getByText("Paused · End to follow")).toBeTruthy();
    await tick(1000);
    expect(out.scrollTop).toBe(100);
    // End resumes following.
    fireEvent.keyDown(out, { key: "End" });
    expect(screen.getByText("Following output")).toBeTruthy();
    expect(out.scrollTop).toBe(500);
  } finally {
    height.mockRestore();
    client.mockRestore();
  }
});

test("an ended task with no output says so instead of a blank well", async () => {
  show(claudeTasks(), "bt-stopped", {
    backgroundTaskOutput: vi
      .fn<ChatClient["backgroundTaskOutput"]>()
      .mockResolvedValue(read({ complete: true })),
  });
  await tick();
  expect(screen.getByText("No output.")).toBeTruthy();
});

test.each([
  ["bt-failed", "Failed"],
  ["bt-stopped", "Stopped"],
  ["bt-done", "Completed"],
  ["bt-lost", "Contact lost"],
  ["bt-run", "Running"],
  ["bt-monitor", "Monitoring"],
])("%s reads %s in its head", async (taskId, word) => {
  show(claudeTasks(), taskId);
  await tick();
  expect(screen.getAllByText(word).length).toBeGreaterThan(0);
});

test("a task whose contact is lost says so and has no Stop", async () => {
  show(claudeTasks(), "bt-lost");
  await tick();
  expect(screen.getByText(/lost contact with this task/)).toBeTruthy();
  expect(screen.getByText("Output stopped when ticketd quit")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Stop task" })).toBeNull();
});

test("a clipped task log can wrap and copy its output", async () => {
  const writeText = vi.fn().mockResolvedValue(undefined);
  Object.assign(navigator, { clipboard: { writeText } });
  const width = vi
    .spyOn(HTMLElement.prototype, "scrollWidth", "get")
    .mockReturnValue(400);
  const client = vi
    .spyOn(HTMLElement.prototype, "clientWidth", "get")
    .mockReturnValue(200);
  try {
    show(claudeTasks(), "bt-run");
    await tick();
    const wrap = screen.getByRole("button", { name: "Wrap" });
    fireEvent.click(wrap);
    expect(wrap.getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(screen.getByRole("button", { name: "Copy output" }));
    await tick();
    expect(writeText).toHaveBeenCalledWith(
      "> vitest run\n RUN  v3.2.4\n ✓ src/api/rate-limit.test.ts (12 tests) 1.2s\n",
    );
  } finally {
    width.mockRestore();
    client.mockRestore();
  }
});

test("the tab opens from a background-task target and closes with the bar", async () => {
  const fixture = claudeTasks();
  const chat = fixture.chat.chat;
  const client = createMockChatClient({ chats: [fixture.chat] });
  const store = createOwnerTabsRegistry().forOwner({
    kind: "chat",
    id: chat.id,
  });
  render(
    <ChatClientContext value={client}>
      <BackgroundTasksContext
        value={{
          tasks: chat.background_tasks,
          harness: "Claude Code",
          owner: () => null,
        }}
      >
        <ChatFileTabs
          chatId={chat.id}
          conversation="Main Chat"
          store={store}
          onReturn={() => {}}
        >
          <p>Transcript</p>
        </ChatFileTabs>
      </BackgroundTasksContext>
    </ChatClientContext>,
  );
  act(() =>
    store.open({
      kind: "background-task",
      taskId: "bt-run",
      title: "Run the API tests",
    }),
  );
  await tick();
  expect(
    screen.getByRole("tab", { name: "Run the API tests", selected: true }),
  ).toBeTruthy();
  act(() =>
    store.open({
      kind: "background-task",
      taskId: "bt-run",
      title: "Run the API tests",
    }),
  );
  expect(screen.getAllByRole("tab")).toHaveLength(2);
});

const base = claudeTasks().chat.chat.background_tasks;
const taskOf = (id: string): BackgroundTask => base.find((t) => t.id === id)!;

test.each([
  ["bt-run", /^Background · ?Running/],
  ["bt-monitor", /^Background · ?Monitoring$/],
  ["bt-done", /^Background · ?Completed/],
  ["bt-failed", /^Background · ?Failed$/],
  ["bt-stopped", /^Background · ?Stopped$/],
  ["bt-lost", /^Background · ?Contact lost$/],
])("the Step badge for %s reads %s", (id, words) => {
  render(<BackgroundTaskBadge task={taskOf(id)} onOpen={() => {}} />);
  const badge = screen.getByRole("button", { name: /^Background task/ });
  expect(badge.textContent?.replace(/\s+/g, " ").trim()).toMatch(words);
  expect(badge.querySelector(".ui-spin")).toBeNull();
});

test("the Step badge opens the task's tab and follows the task's state", () => {
  const onOpen = vi.fn();
  const view = render(
    <BackgroundTaskBadge task={taskOf("bt-run")} onOpen={onOpen} />,
  );
  fireEvent.click(screen.getByRole("button"));
  expect(onOpen).toHaveBeenCalledOnce();
  view.rerender(
    <BackgroundTaskBadge task={taskOf("bt-failed")} onOpen={onOpen} />,
  );
  expect(screen.getByRole("button").textContent).toContain("Failed");
});

test("the Step badge says a change of state in a hidden live region", () => {
  const view = render(
    <BackgroundTaskBadge task={taskOf("bt-run")} onOpen={() => {}} />,
  );
  const status = screen.getByRole("status");
  expect(status.className).toContain("sr-only");
  expect(status.textContent).toBe("Running");
  view.rerender(
    <BackgroundTaskBadge task={taskOf("bt-failed")} onOpen={() => {}} />,
  );
  expect(screen.getByRole("status").textContent).toBe("Failed");
});

test("the originating Step carries the badge, which opens the tab", () => {
  const opened = vi.fn();
  render(
    <BackgroundTasksContext
      value={{ tasks: base, harness: "Claude Code", owner: () => null }}
    >
      <ChatFilesContext.Provider value={{ folder: "app", preview: opened }}>
        <StepRow
          harness="Claude Code"
          live
          step={{
            kind: "run",
            target: "npm test",
            command: "npm test",
            state: "done",
            sourceKeys: ["tool-bt-run:0"],
            toolId: "tool-bt-run",
          }}
        />
      </ChatFilesContext.Provider>
    </BackgroundTasksContext>,
  );
  fireEvent.click(screen.getByRole("button", { name: /^Background task/ }));
  expect(opened.mock.calls[0]?.[0]).toMatchObject({
    kind: "background-task",
    taskId: "bt-run",
  });
});

test("the footer shows the recorded output path; Exit N and the lost time come from the host", async () => {
  show(claudeTasks(), "bt-failed");
  await tick();
  expect(screen.getByText(/tasks\/bt-failed\.output$/)).toBeTruthy();
  expect(screen.getByText("Exit 1")).toBeTruthy();
  cleanup();
  show(claudeTasks(), "bt-lost");
  await tick();
  expect(screen.getByText(/Last read /)).toBeTruthy();
  expect(screen.getByText(/when it quit at /)).toBeTruthy();
  // Lost keeps the path: the design's footer reads "Output stopped when ticketd quit" and where it was.
  expect(screen.getByText("Output stopped when ticketd quit")).toBeTruthy();
});

test.each([
  ["bt-monitor", ".lucide-activity"],
  ["bt-run", ".lucide-terminal"],
])("the Step of %s wears its kind's icon", (id, icon) => {
  const task = {
    ...taskOf(id),
    state: "completed" as const,
    tool_id: "tool-x",
  };
  const { container } = render(
    <BackgroundTasksContext
      value={{ tasks: [task], harness: "Claude Code", owner: () => null }}
    >
      <ChatFilesContext.Provider value={{ folder: "app", preview: vi.fn() }}>
        <StepRow
          harness="Claude Code"
          live
          step={{
            kind: "run",
            target: "tail -f x",
            command: "tail -f x",
            state: "done",
            sourceKeys: ["tool-x:0"],
            toolId: "tool-x",
          }}
        />
      </ChatFilesContext.Provider>
    </BackgroundTasksContext>,
  );
  expect(container.querySelector(`.chat-row-icon ${icon}`)).toBeTruthy();
});
