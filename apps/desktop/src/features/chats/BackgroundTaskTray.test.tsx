// @vitest-environment jsdom
import { TestReads } from "@/lib/workspace-reads/testing";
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

test("Antigravity cannot stop one task: Stop in the composer says what it ends", async () => {
  const ag = (id: string) => task({ id, stoppable: false });
  await open(chatOf([ag("a"), ag("b")], { harness: "antigravity" }));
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
  await user.click(screen.getByRole("radio", { name: /^Active/ }));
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
  expect(
    toggle.querySelector('[data-slot="status-dot"]')?.getAttribute("data-tone"),
  ).toBe("attention");
});

test("an interrupted Turn is not masked by its running tasks on the header toggle", async () => {
  await open(chatOf([shell, second], { activity: "interrupted" }));
  const toggle = screen.getByRole("button", { name: /^Details/ });
  expect(toggle.getAttribute("aria-label")).toBe(
    "Details. Interrupted · 2 background tasks still running",
  );
  expect(
    toggle.querySelector('[data-slot="status-dot"]')?.getAttribute("data-tone"),
  ).toBe("attention");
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
  render(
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
