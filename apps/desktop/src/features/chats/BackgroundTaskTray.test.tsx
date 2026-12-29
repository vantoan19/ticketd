// @vitest-environment jsdom
import { TestReads } from "@/lib/workspace-reads/testing";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import {
  backgroundTaskSchema,
  ChatClientContext,
  type BackgroundTask,
  type TranscriptItem,
} from "@/features/chats/client";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { ChatsView } from "@/features/chats/ChatsView";
import { RestartNotice } from "@/features/chats/SubAgentNotices";
import { stopWords } from "@/features/chats/model";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

afterEach(() => {
  cleanup();
  localStorage.clear();
});

const started = new Date(Date.now() - 125_000).toISOString();

function task(over: Partial<BackgroundTask> & { id: string }): BackgroundTask {
  return backgroundTaskSchema.parse({
    native_id: `native-${over.id}`,
    kind: "command",
    state: "running",
    title: over.id,
    started_at: started,
    stoppable: true,
    ...over,
  });
}

const HARNESSES = {
  claude: { id: "claude-code", name: "Claude Code" },
  antigravity: { id: "antigravity", name: "Antigravity" },
} as const;

function chatOf(
  tasks: BackgroundTask[],
  options: {
    harness?: keyof typeof HARNESSES;
    activity?: "idle" | "failed" | "working" | "interrupted";
    items?: TranscriptItem[];
    restart?: { background_tasks: string[] };
  } = {},
) {
  return {
    chat: chatState({
      id: "bg",
      title: "Run the checks",
      harness: HARNESSES[options.harness ?? "claude"],
      activity: options.activity ?? "idle",
      background_tasks: tasks,
      ...(options.restart && {
        restart_notice: {
          sub_agents: [],
          background_tasks: options.restart.background_tasks,
          resume: false,
        },
      }),
    }),
    items: options.items ?? [],
  };
}

async function open(chat: ReturnType<typeof chatOf>) {
  const client = createMockChatClient({ chats: [chat] });
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <TestReads>
          <ChatsView />
        </TestReads>
      </ChatProvider>
    </ChatClientContext>,
  );
  fireEvent.click(
    await screen.findByRole("button", { name: /^Run the checks/ }),
  );
  await screen.findByRole("heading", { name: "Run the checks" });
  return client;
}

const tray = () => document.querySelector<HTMLElement>(".chat-tray")!;

const shell = task({ id: "api", title: "Run the API tests" });
const second = task({ id: "lint", title: "Lint the API" });
const monitor = task({
  id: "watch",
  kind: "monitor",
  title: "Watch the deploy log",
});

test("one running task is a pill that names itself and opens its log tab", async () => {
  await open(chatOf([shell]));
  const pill = within(tray()).getByRole("button", {
    name: "Shell Run the API tests, running",
  });
  expect(pill.className).toContain("chat-plan-pill");
  expect(pill.textContent).toMatch(/^Run the API tests·2m \d+s$/);
  fireEvent.click(pill);
  const panel = within(
    await screen.findByRole("complementary", { name: "Tabs" }),
  );
  expect(
    panel.getByRole("tab", { name: "Run the API tests", selected: true }),
  ).toBeTruthy();
  expect(
    panel.getByRole("heading", { name: "Run the API tests" }),
  ).toBeTruthy();
});

test("a task that only watches reads Monitoring with a still icon", async () => {
  await open(chatOf([monitor]));
  const pill = within(tray()).getByRole("button", {
    name: /Watch the deploy log/,
  });
  expect(pill.textContent).toBe("Watch the deploy log·Monitoring");
  expect(pill.querySelector(".ui-spin")).toBeNull();
});

test("several tasks count by kind and list per row with Open and Stop", async () => {
  const user = userEvent.setup();
  const client = await open(chatOf([shell, second, monitor]));
  const stop = vi.spyOn(client, "stopBackgroundTask");
  const pill = within(tray()).getByRole("button", {
    name: "2 shells · 1 monitor",
  });
  expect(pill.className).toContain("chat-plan-pill");
  await user.click(pill);
  const list = await screen.findByRole("dialog", {
    name: "Running background tasks",
  });
  expect(within(list).getByText("Monitoring")).toBeTruthy();
  within(list).getByRole("button", { name: "Stop Lint the API" }).focus();
  await user.keyboard("{Enter}");
  expect(stop).toHaveBeenCalledWith("bg", "lint");
  // It leaves the list as it ends: the pill counts what still runs.
  await waitFor(() =>
    expect(
      within(tray()).getByRole("button", { name: "1 shell · 1 monitor" }),
    ).toBeTruthy(),
  );
  expect(document.activeElement).toBe(
    within(list).getByRole("button", {
      name: /^Open Monitor Watch the deploy log/i,
    }),
  );
  await user.keyboard("{ArrowUp}{Enter}");
  const panel = within(
    await screen.findByRole("complementary", { name: "Tabs" }),
  );
  expect(
    panel.getByRole("tab", { name: "Run the API tests", selected: true }),
  ).toBeTruthy();
  expect(
    panel.getByRole("heading", { name: "Run the API tests" }),
  ).toBeTruthy();
});

test("stopping a task from the list focuses the remaining task, then the composer when it ends", async () => {
  const user = userEvent.setup();
  const client = await open(chatOf([shell, second]));
  const opener = within(tray()).getByRole("button", { name: "2 shells" });
  opener.focus();
  await user.keyboard("{Enter}");
  const list = await screen.findByRole("dialog", {
    name: "Running background tasks",
  });
  expect(document.activeElement).toBe(
    within(list).getByRole("button", { name: /^Open Shell Run the API tests/ }),
  );
  await user.tab();
  expect(document.activeElement).toBe(
    within(list).getByRole("button", { name: "Stop Run the API tests" }),
  );
  await user.keyboard("{Enter}");
  const remaining = await screen.findByRole("button", {
    name: "Shell Lint the API, running",
  });
  expect(document.activeElement).toBe(remaining);

  await act(() => client.stopBackgroundTask("bg", "lint"));
  await waitFor(() => expect(remaining.isConnected).toBe(false));
  expect(document.activeElement).toBe(
    screen.getByPlaceholderText("Message Claude Code"),
  );
});

test("the pill leaves when nothing runs", async () => {
  await open(
    chatOf([
      task({ id: "done", state: "completed", stoppable: false }),
      task({ id: "bad", state: "failed", stoppable: false }),
    ]),
  );
  expect(tray().querySelector(".chat-task-pill")).toBeNull();
});

test("Antigravity cannot stop one task: no Stop rows, one note, and Stop in the composer says what it ends", async () => {
  const user = userEvent.setup();
  const ag = (id: string) => task({ id, stoppable: false });
  await open(chatOf([ag("a"), ag("b")], { harness: "antigravity" }));
  await user.click(within(tray()).getByRole("button", { name: "2 shells" }));
  const list = await screen.findByRole("dialog", {
    name: "Running background tasks",
  });
  expect(within(list).queryByRole("button", { name: /^Stop/ })).toBeNull();
  expect(
    within(list).getAllByText(/can't stop one background task/),
  ).toHaveLength(1);
  expect(
    within(tray()).getByRole("button", {
      name: "Stop Antigravity and its 2 background tasks",
    }),
  ).toBeTruthy();
});

test("Monitoring never blocks the composer", async () => {
  const user = userEvent.setup();
  const client = await open(chatOf([shell]));
  const box = within(tray()).getByRole("textbox");
  expect(box.hasAttribute("disabled")).toBe(false);
  fireEvent.change(box, { target: { value: "keep going" } });
  const send = within(tray()).getByRole("button", { name: /^Send/ });
  expect(send.hasAttribute("disabled")).toBe(false);
  const stop = vi.spyOn(client, "stop");
  await user.click(
    within(tray()).getByRole("button", { name: "Stop 1 background task" }),
  );
  expect(stop).toHaveBeenCalledWith("bg");
});

test("the Chats row reads Monitoring with a teal dot and a short detail, under Active too", async () => {
  const user = userEvent.setup();
  await open(chatOf([shell, second]));
  const row = screen.getByRole("button", { name: /^Run the checks/ });
  const status = row.querySelector<HTMLElement>(".chat-status")!;
  expect(status.textContent?.replace(/\s/g, " ")).toBe("Monitoring · 2 tasks");
  expect(
    status.querySelector('[data-slot="status-dot"]')?.getAttribute("data-tone"),
  ).toBe("monitoring");
  await user.click(screen.getByRole("button", { name: "Filter Chats" }));
  await user.click(screen.getByRole("radio", { name: "Active" }));
  expect(
    screen.getByRole("radio", { name: "Active", checked: true }),
  ).toBeTruthy();
  expect(screen.getByRole("button", { name: /^Run the checks/ })).toBeTruthy();
});

test("the header toggle carries Monitoring and the count while Chat details is hidden", async () => {
  await open(chatOf([shell, second]));
  const toggle = screen.getByRole("button", { name: /^Details/ });
  expect(toggle.getAttribute("aria-label")).toBe(
    "Details. Monitoring · 2 background tasks running",
  );
});

test("Failed stays unmasked while tasks run", async () => {
  await open(chatOf([shell, second], { activity: "failed" }));
  const row = screen.getByRole("button", { name: /^Run the checks/ });
  const status = row.querySelector<HTMLElement>(".chat-status")!;
  expect(status.textContent).toMatch(/^Failed/);
  expect(status.textContent).not.toMatch(/Monitoring/);
  const toggle = screen.getByRole("button", { name: /^Details/ });
  expect(toggle.getAttribute("aria-label")).toBe(
    "Details. Failed · 2 background tasks still running",
  );
  // A failure alone asks nothing of the person, so it has no dot.
  expect(toggle.querySelector('[data-slot="status-dot"]')).toBeNull();
});

test("an interrupted Turn is not masked by its running tasks on the header toggle", async () => {
  await open(chatOf([shell, second], { activity: "interrupted" }));
  const toggle = screen.getByRole("button", { name: /^Details/ });
  expect(toggle.getAttribute("aria-label")).toBe(
    "Details. Interrupted · 2 background tasks still running",
  );
  // A failure alone asks nothing of the person, so it has no dot.
  expect(toggle.querySelector('[data-slot="status-dot"]')).toBeNull();
});

test("a monitor beside a Chat that is done shows a quiet count, not a status", async () => {
  await open(chatOf([monitor]));
  const row = screen.getByRole("button", { name: /^Run the checks/ });
  expect(row.querySelector(".chat-status")?.textContent).not.toMatch(
    /Monitoring/,
  );
  const quiet = row.querySelector<HTMLElement>(".chat-row-quiet")!;
  expect(quiet.textContent).toContain("1");
  expect(quiet.textContent).toContain("1 background task running");
});

test("Stop words list the tasks, and say what Antigravity ends", () => {
  const base = {
    activity: "idle",
    turn_running: null,
    sub_agents: [] as never[],
  } as const;
  const claude = { name: "Claude Code" };
  expect(stopWords({ ...base, harness: claude })).toBe("Stop");
  expect(
    stopWords({ ...base, harness: claude, background_tasks: [shell, second] }),
  ).toBe("Stop 2 background tasks");
  expect(
    stopWords({
      ...base,
      activity: "working",
      harness: claude,
      background_tasks: [shell],
    }),
  ).toBe("Stop the turn and 1 background task");
  expect(
    stopWords({
      ...base,
      harness: { name: "Antigravity" },
      background_tasks: [task({ id: "x", stoppable: false })],
    }),
  ).toBe("Stop Antigravity and its 1 background task");
});

test("the lost-contact notice names the tasks and what the next message does", () => {
  const { container } = render(
    <RestartNotice
      notice={{
        sub_agents: [],
        background_tasks: ["a", "b"],
        resume: false,
      }}
      harness="Claude Code"
    />,
  );
  expect(
    container.querySelector(
      '[data-wait-card="notice"] [data-slot="status-dot"][data-tone="attention"]',
    ),
  ).not.toBeNull();
  expect(
    screen.getByText("2 background tasks lost contact when ticketd quit"),
  ).toBeTruthy();
  expect(
    screen.getByText(
      "Your next message tells Claude Code, so it can check on them.",
    ),
  ).toBeTruthy();
});

test("the sent message carries a caption that opens to the exact note", async () => {
  const user = userEvent.setup();
  const text =
    "ticketd quit while 2 background tasks were running and lost contact with them.";
  await open(
    chatOf([task({ id: "a", state: "lost", stoppable: false })], {
      items: [
        {
          id: "u1",
          at: "2026-12-05T10:00:00Z",
          kind: "user",
          text: "Did the sync tests pass?",
          delivery: "delivered",
          note: {
            kind: "lost_background_tasks",
            sub_agents: [],
            background_tasks: ["a", "b"],
            text,
          },
        },
      ],
    }),
  );
  const caption = await screen.findByRole("button", {
    name: "With a note on 2 lost background tasks",
  });
  expect(caption.getAttribute("aria-expanded")).toBe("false");
  await user.click(caption);
  expect(screen.getByText(text)).toBeTruthy();
});

test("a quiet monitoring task renders a calm monitoring StatusDot in .chat-tray-whisper", async () => {
  await open(chatOf([monitor]));
  const whisper = tray().querySelector<HTMLElement>(".chat-tray-whisper");
  expect(whisper).toBeTruthy();
  const pill = within(whisper!).getByRole("button", {
    name: /Watch the deploy log/,
  });
  expect(
    pill.querySelector('[data-slot="status-dot"]')?.getAttribute("data-tone"),
  ).toBe("monitoring");
});
