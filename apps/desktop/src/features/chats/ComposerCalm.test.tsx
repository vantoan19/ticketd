// @vitest-environment jsdom
import userEvent from "@testing-library/user-event";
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
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, expect, test, vi } from "vitest";
import {
  backgroundTaskSchema,
  ChatClientContext,
  type TranscriptItem,
} from "@/features/chats/client";
import { subAgentPartFixtures } from "@/features/chats/sub-agent-part-fixtures";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { ChatsView } from "@/features/chats/ChatsView";
import { StatusLineContext } from "@/components/ui/use-status-line";
import { StatusLineRegion } from "@/components/ui/status-line";
import {
  chatState,
  createMockChatClient,
  type MockChat,
} from "@/features/chats/mock-client";
import { ActivityDock } from "@/features/chats/ActivityDock";
import { QuestionDrafts } from "@/features/chats/question-drafts";
import { steersAwaitingRead } from "@/features/chats/steer-caption";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

afterEach(cleanup);

const at = "2026-11-10T10:00:00Z";
const approval: TranscriptItem = {
  id: "req-1",
  at,
  kind: "request",
  request: "approval",
  title: "Codex wants to run",
  subject: "npm install demo-package",
  options: [
    { id: "once", label: "Allow once", approval_scope: "allow_once" },
    { id: "deny", label: "Deny", approval_scope: "deny_once" },
  ],
  free_text: false,
  state: "pending",
};
const steer = (
  id: string,
  delivery: "delivered" | "sending",
): TranscriptItem => ({
  id,
  at,
  kind: "user",
  steer: true,
  text: "Use the shorter name",
  delivery,
});

async function open(chat: MockChat, tree = (view: React.ReactNode) => view) {
  const client = createMockChatClient({ chats: [chat] });
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        {tree(
          <StatusLineRegion>
            <TestReads>
              <ChatsView />
            </TestReads>
          </StatusLineRegion>,
        )}
      </ChatProvider>
    </ChatClientContext>,
  );
  fireEvent.click(
    await screen.findByRole("button", {
      name: new RegExp(`^${chat.chat.title}`),
    }),
  );
  await screen.findByRole("heading", { name: chat.chat.title });
  return client;
}
const working = (items: TranscriptItem[]): MockChat => ({
  chat: chatState({ id: "c1", title: "Demo Chat", activity: "working" }),
  items,
});

test("a steer the harness has taken says when it is read, until the agent answers after it", async () => {
  const client = await open(working([steer("s1", "delivered")]));
  expect(
    screen.getByText("Codex reads this after its current step"),
  ).toBeTruthy();
  act(() =>
    client.push("c1", {
      id: "r1",
      at,
      kind: "response",
      text: "Renaming it now.",
      state: "streaming",
    }),
  );
  await waitFor(() =>
    expect(screen.queryByText(/reads this after its current step/)).toBeNull(),
  );
});

test("a steer that interrupts tools says the harness is switching to it", async () => {
  await open({
    chat: chatState({
      id: "c1",
      title: "Demo Chat",
      activity: "working",
      steering: { available: true, interrupts_tools: true },
    }),
    items: [steer("s1", "delivered")],
  });
  expect(screen.getByText("Codex is switching to this")).toBeTruthy();
  expect(screen.queryByText(/reads this after its current step/)).toBeNull();
});

test("a steer still being sent keeps its own caption, and none is said once the turn is over", () => {
  const items = [steer("s1", "sending"), steer("s2", "delivered")];
  expect([...steersAwaitingRead(items, true)]).toEqual(["s2"]);
  expect([...steersAwaitingRead(items, false)]).toEqual([]);
  const acted: TranscriptItem = {
    id: "r1",
    at,
    kind: "response",
    text: "Done",
    state: "complete",
  };
  expect([...steersAwaitingRead([...items, acted], true)]).toEqual([]);
});

test("after Deny the box takes focus and invites what to do instead, until the next message", async () => {
  await open({
    chat: chatState({ id: "c1", title: "Demo Chat", activity: "waiting" }),
    items: [approval],
  });
  fireEvent.click(screen.getByRole("button", { name: "Deny" }));
  const box = await screen.findByLabelText("Tell Codex what to do instead");
  expect(document.activeElement).toBe(box);
  fireEvent.change(box, { target: { value: "Use the cached copy" } });
  fireEvent.click(screen.getByRole("button", { name: "Queue" }));
  await screen.findByLabelText("Queue for Codex");
});

test("allowing a request leaves the box with its usual words", async () => {
  await open({
    chat: chatState({ id: "c1", title: "Demo Chat", activity: "waiting" }),
    items: [approval],
  });
  fireEvent.click(screen.getByRole("button", { name: "Allow once" }));
  await screen.findByLabelText("Queue for Codex");
  expect(screen.queryByLabelText(/what to do instead/)).toBeNull();
});

test("a Chat asks the pane's status line to rise from its tray, not from the pane's bottom edge", async () => {
  const setAbove = vi.fn();
  const region = {
    show: () => {},
    dismiss: () => {},
    setInset: () => {},
    setAbove,
  };
  const client = createMockChatClient({ chats: [working([])] });
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <StatusLineContext value={region}>
          <TestReads>
            <ChatsView />
          </TestReads>
        </StatusLineContext>
      </ChatProvider>
    </ChatClientContext>,
  );
  fireEvent.click(await screen.findByRole("button", { name: /^Demo Chat/ }));
  await screen.findByRole("heading", { name: "Demo Chat" });
  const asked = setAbove.mock.calls
    .map(([element]) => element as HTMLElement | null)
    .filter((element) => element !== null);
  expect(asked.at(-1)?.classList.contains("chat-tray")).toBe(true);
});

const chatsCss = readFileSync(join(__dirname, "chats.css"), "utf8").replace(
  /\/\*[\s\S]*?\*\//g,
  "",
);
const chatsRoles = readFileSync(
  join(__dirname, "../../components/ui/surface-roles/chats-chats.css"),
  "utf8",
).replace(/\/\*[\s\S]*?\*\//g, "");

test("bottom tray uses pure --surface with a 28px scroll fade on .chat-reading and transcript scroll clearance", () => {
  const dockRoles = /\.chat-dock \{([^}]*)\}/.exec(chatsRoles)?.[1] ?? "";
  expect(dockRoles).toContain("background: var(--surface)");
  expect(dockRoles).not.toContain("border-top");
  expect(chatsRoles).not.toContain(".chat-dock::before");
  expect(chatsCss).not.toContain(".chat-dock::before");
  expect(chatsRoles).toMatch(
    /\.chat-reading::after \{[^}]*linear-gradient\(to bottom, transparent, var\(--surface\)\)/,
  );
  expect(chatsRoles).toMatch(
    /\.chat-jump \{[^}]*background: var\(--surface\);/,
  );
  expect(chatsCss).toMatch(/\.chat-reading \{[^}]*z-index: 1;/);
  expect(chatsCss).toMatch(/\.chat-dock \{[^}]*z-index: 10;/);
  expect(chatsCss).toMatch(
    /\.chat-reading::after \{[^}]*height: 28px;[^}]*pointer-events: none;[^}]*z-index: 2;/,
  );
  expect(chatsCss).toMatch(
    /\.chat-reading:has\(\.chat-jump\[data-shown\]\)::after \{[^}]*bottom: 40px;/,
  );
  expect(chatsCss).toMatch(
    /\.chat-scroll \{[^}]*padding: var\(--chat-top-padding\) var\(--chat-gutter\) 12px;[^}]*scroll-padding-block: 16px;/,
  );
  expect(chatsCss).toMatch(/\.chat-jump \{[^}]*z-index: 3;/);
  expect(chatsCss).toMatch(/\.chat-tray \.chat-composer \{[^}]*z-index: auto;/);
  expect(chatsCss).toMatch(/\.chat-tray \.chat-menu \{[^}]*overflow-y: auto;/);
  const trayRoles = /\.chat-tray \{([^}]*)\}/.exec(chatsRoles)?.[1] ?? "";
  expect(trayRoles).toContain("background: transparent");
  expect(trayRoles).toContain("box-shadow: none");
});

test("sub-agents, background tasks and the Plan have one pill each above the composer (T-UB837)", async () => {
  const base = subAgentPartFixtures().plan;
  const monitor = backgroundTaskSchema.parse({
    id: "watch",
    native_id: "native-watch",
    kind: "monitor",
    state: "running",
    title: "Watch the deploy log",
    started_at: at,
    stoppable: true,
  });
  await open({
    ...base,
    chat: {
      ...base.chat,
      background_tasks: [monitor],
    },
  });
  const hideDetails = screen.queryAllByRole("button", {
    name: /^Details/,
  })[0];
  if (hideDetails?.getAttribute("aria-pressed") === "true") {
    fireEvent.click(hideDetails);
  }
  const tray = document.querySelector<HTMLElement>(".chat-tray")!;
  const form = tray.querySelector<HTMLFormElement>("form.chat-composer")!;
  const running = within(tray).getByRole("group", {
    name: "Running in this Chat",
  });
  // Above the bottom-anchored composer.
  expect(
    form.compareDocumentPosition(running) & Node.DOCUMENT_POSITION_PRECEDING,
  ).toBeTruthy();
  expect(running.classList.contains("chat-running")).toBe(true);
  const strip = within(running).getByRole("button", {
    name: "2 sub-agents working",
  });
  const taskPill = within(running).getByRole("button", {
    name: /Watch the deploy log/,
  });
  const plan = within(running).getByRole("button", { name: /2 of 4 done/ });
  // One pill per kind, in this order, with no separators between them.
  expect([...running.children]).toEqual([strip, taskPill, plan]);
  expect(running.querySelectorAll(".chat-whisper-sep")).toHaveLength(0);
  expect(running.textContent).not.toMatch(/\bworkers?\b/i);
});

test("queued items embed transparently inside form.chat-composer above the field, collapsing 1 item to a single row", async () => {
  await open(working([]));
  const box = screen.getByLabelText("Queue for Codex");
  fireEvent.change(box, { target: { value: "then run the build" } });
  fireEvent.keyDown(box, { key: "Enter" });

  const form = document.querySelector<HTMLFormElement>(
    ".chat-tray form.chat-composer",
  )!;
  const queue = await within(form).findByRole("list", {
    name: "Queued messages",
  });
  const queueWrap = queue.closest<HTMLElement>(".chat-queue")!;
  expect(queueWrap.hasAttribute("data-single")).toBe(true);
  const field = form.querySelector<HTMLElement>(".chat-composer-field")!;
  expect(
    queueWrap.compareDocumentPosition(field) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  expect(within(queueWrap).getByRole("button", { name: "Steer" })).toBeTruthy();
  expect(
    within(queueWrap).getByRole("button", { name: "Edit in the message box" }),
  ).toBeTruthy();
  expect(
    within(queueWrap).getByRole("button", { name: "Remove from queue" }),
  ).toBeTruthy();

  fireEvent.change(box, { target: { value: "and write release notes" } });
  fireEvent.keyDown(box, { key: "Enter" });
  await waitFor(() =>
    expect(queueWrap.hasAttribute("data-single")).toBe(false),
  );
});

test("pending requests show a 1 of N pager with Previous and Next controls that cycle requests without stealing composer focus", async () => {
  const req2: TranscriptItem = {
    id: "req-2",
    at,
    kind: "request",
    request: "approval",
    title: "Codex wants to run",
    subject: "git status",
    options: [
      { id: "once", label: "Allow once", approval_scope: "allow_once" },
      { id: "deny", label: "Deny", approval_scope: "deny_once" },
    ],
    free_text: false,
    state: "pending",
  };
  await open({
    chat: chatState({ id: "c1", title: "Demo Chat", activity: "waiting" }),
    items: [approval, req2],
  });
  const box = screen.getByRole("textbox", { name: /Codex/ });
  act(() => box.focus());
  expect(document.activeElement).toBe(box);

  await screen.findByText("1 of 2");
  expect(screen.getByText("npm install demo-package")).toBeTruthy();
  const prev = screen.getByRole("button", { name: "Previous request" });
  const next = screen.getByRole("button", { name: "Next request" });
  expect(prev.closest(".chat-request-pager")).toBe(
    next.closest(".chat-request-pager"),
  );

  // Mouse clicks preserve focus in the composer.
  const down = fireEvent.mouseDown(next);
  expect(down).toBe(false);
  fireEvent.click(next);
  await screen.findByText("2 of 2");
  expect(screen.getByText("git status")).toBeTruthy();
  expect(document.activeElement).toBe(box);

  // Previous wraps/steps back to the first request cleanly.
  fireEvent.click(screen.getByRole("button", { name: "Previous request" }));
  await screen.findByText("1 of 2");
  expect(screen.getByText("npm install demo-package")).toBeTruthy();
});

test("clicking either connector request pager lets Escape return to the composer", async () => {
  const user = userEvent.setup();
  const connectorApproval = {
    ...approval,
    title: "Change the first page",
    connector_approval: {
      place: "Release checklist",
      before: null,
      exact: "{}",
    },
  };
  const client = await open({
    chat: chatState({ id: "c1", title: "Demo Chat", activity: "waiting" }),
    items: [
      connectorApproval,
      { ...connectorApproval, id: "req-2", title: "Change the second page" },
    ],
  });
  const answer = vi.spyOn(client, "answer");
  const composer = screen.getByRole<HTMLTextAreaElement>("textbox", {
    name: /Codex/,
  });
  fireEvent.change(composer, { target: { value: "Keep my draft" } });

  for (const [pager, current, request] of [
    ["Next request", "Change the first page", "Change the second page"],
    ["Previous request", "Change the second page", "Change the first page"],
  ] as const) {
    const title = screen.getByRole("heading", { name: current });
    act(() => title.focus());
    expect(document.activeElement).toBe(title);
    const button = screen.getByRole("button", { name: pager });
    fireEvent.mouseDown(button);
    fireEvent.click(button, { detail: 1 });
    await screen.findByRole("heading", { name: request });
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: pager }),
    );
    await user.keyboard("{Escape}");
    expect(document.activeElement).toBe(composer);
    expect(composer.value).toBe("Keep my draft");
  }

  const next = screen.getByRole("button", { name: "Next request" });
  fireEvent.mouseDown(next);
  fireEvent.click(next, { detail: 1 });
  await screen.findByRole("heading", { name: "Change the second page" });
  expect(document.activeElement).toBe(composer);
  expect(composer.value).toBe("Keep my draft");
  expect(answer).not.toHaveBeenCalled();
});

test("keyboard Enter and Space on request pager retain button focus, isolate per-request drafts, and update aria-live", async () => {
  const user = userEvent.setup();
  const q1: TranscriptItem = {
    id: "q-1",
    at,
    kind: "request",
    request: "question",
    title: "Target branch?",
    options: [],
    free_text: true,
    state: "pending",
  };
  const q2: TranscriptItem = {
    id: "q-2",
    at,
    kind: "request",
    request: "question",
    title: "Deploy region?",
    options: [],
    free_text: true,
    state: "pending",
  };
  await open({
    chat: chatState({ id: "c1", title: "Demo Chat", activity: "waiting" }),
    items: [q1, q2],
  });

  const liveText = () =>
    [...document.querySelectorAll('.chat-dock .sr-only[aria-live="polite"]')]
      .map((el) => el.textContent)
      .filter(Boolean)
      .join("|");

  expect(await screen.findByText("1 of 2")).toBeTruthy();
  expect(liveText()).toBe("1 of 2: Target branch?");

  // Card 1 uses the main composer for its draft.
  const composerBox = screen.getByRole("textbox", {
    name: /Answer, or pick above/,
  });
  fireEvent.change(composerBox, { target: { value: "release" } });
  expect((composerBox as HTMLTextAreaElement).value).toBe("release");

  // Enter on Next steps to card 2 and preserves focus on Next.
  const next = screen.getByRole("button", { name: "Next request" });
  act(() => next.focus());
  await user.keyboard("{Enter}");

  await screen.findByText("2 of 2");
  expect(screen.getByText("Deploy region?")).toBeTruthy();
  expect(liveText()).toBe("2 of 2: Deploy region?");
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Next request" }),
  );

  // The message box now answers card 2, with a draft of its own.
  const answerBox = () =>
    screen.getByRole<HTMLTextAreaElement>("textbox", {
      name: /Answer, or pick above/,
    });
  expect(answerBox().value).toBe("");
  fireEvent.change(answerBox(), { target: { value: "us-east-1" } });
  expect(answerBox().value).toBe("us-east-1");

  // Space on Previous steps back to card 1 and preserves focus on Previous.
  const prev = screen.getByRole("button", { name: "Previous request" });
  act(() => prev.focus());
  await user.keyboard(" ");

  await screen.findByText("1 of 2");
  expect(screen.getByText("Target branch?")).toBeTruthy();
  expect(liveText()).toBe("1 of 2: Target branch?");
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Previous request" }),
  );
  expect(answerBox().value).toBe("release");

  // Step forward once more to verify card 2 draft survived.
  fireEvent.click(screen.getByRole("button", { name: "Next request" }));
  await screen.findByText("2 of 2");
  expect(answerBox().value).toBe("us-east-1");
});

test("ActivityDock focusTarget auto-selects and focuses card #2+ when matched", async () => {
  const q1: TranscriptItem & { kind: "request" } = {
    id: "q-1",
    at,
    kind: "request",
    request: "question",
    title: "Target branch?",
    options: [{ id: "main", label: "main" }],
    free_text: false,
    state: "pending",
  };
  const q2: TranscriptItem & { kind: "request" } = {
    id: "q-2",
    at,
    kind: "request",
    request: "question",
    title: "Deploy region?",
    options: [{ id: "us", label: "us-east-1" }],
    free_text: false,
    state: "pending",
  };
  const client = createMockChatClient();
  render(
    <ChatClientContext value={client}>
      <ActivityDock
        chat={chatState({ id: "c1", title: "Demo Chat", activity: "waiting" })}
        requests={[q1, q2]}
        focusTarget={{ id: "q-2", n: 1 }}
        onAnswer={async () => {}}
        questionDrafts={new QuestionDrafts()}
        onLeave={() => {}}
      />
    </ChatClientContext>,
  );
  await screen.findByText("2 of 2");
  const heading = screen.getByRole("heading", { name: "Deploy region?" });
  expect(document.activeElement).toBe(heading);
});

test("approval wraps its command in the recessed well and keeps Copy inside", async () => {
  const approvalWithCommand: TranscriptItem = {
    ...approval,
    command: "npm test -- src/features/chats/ComposerCalm.test.tsx --run",
  };
  await open({
    chat: chatState({ id: "c1", title: "Demo Chat", activity: "waiting" }),
    items: [approvalWithCommand],
  });
  const cmdBox = document.querySelector<HTMLElement>(".chat-approval-command")!;
  expect(cmdBox.querySelector("pre.chat-out")?.textContent).toBe(
    "npm test -- src/features/chats/ComposerCalm.test.tsx --run",
  );
  expect(
    within(cmdBox).getByRole("button", { name: "Copy command" }),
  ).toBeTruthy();
  expect(document.querySelector('[data-slot="approval-footer"]')).toBeTruthy();

  expect(chatsRoles).toMatch(
    /\.chat-approval-command\s*\{[^}]*background:\s*var\(--recessed\);/,
  );
  expect(chatsRoles).toMatch(
    /\.chat-approval-command > \.chat-out\s*\{[^}]*background:\s*transparent;[^}]*box-shadow:\s*none;[^}]*white-space:\s*pre-wrap;/,
  );
  expect(chatsCss).toMatch(
    /\.chat-approval-content\s*\{[^}]*padding:\s*14px 16px 8px;/,
  );
  expect(chatsCss).toMatch(
    /\.chat-request-footer\s*\{[^}]*padding:\s*2px 16px 16px;/,
  );
  expect(chatsCss).toMatch(/\.chat-approval-command\s*\{[^}]*display:\s*flex;/);
});

test("sub-agent view puts ActivityDock above its hairline card and keeps calm Stop and Steer controls", async () => {
  const base = subAgentPartFixtures().reply;
  await open({
    ...base,
    chat: {
      ...base.chat,
      sub_agents: base.chat.sub_agents.map((agent) =>
        agent.id === "sa-bypass"
          ? {
              ...agent,
              capabilities: { ...agent.capabilities, direct_message: true },
            }
          : agent,
      ),
    },
  });
  fireEvent.click(
    screen.getByRole("button", { name: /^Sub-agent Find limiter bypasses/ }),
  );
  await screen.findByRole("heading", { name: "Find limiter bypasses" });
  const subFooter = screen.getByRole("region", {
    name: "Sub-agent status and actions",
  });
  const trayEl = subFooter.querySelector<HTMLElement>(".chat-tray")!;
  const dockSlot = trayEl.querySelector<HTMLElement>(".chat-tray-top")!;
  const form = trayEl.querySelector<HTMLFormElement>("form.chat-composer")!;
  expect(form.hasAttribute("data-bare")).toBe(false);
  expect(
    dockSlot.compareDocumentPosition(form) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  const statusFoot = form.querySelector<HTMLElement>(".chat-subagent-foot")!;
  expect(statusFoot).toBeTruthy();
  expect(
    within(statusFoot)
      .getByRole("button", { name: "Stop Find limiter bypasses" })
      .querySelector(".chat-stop-mark"),
  ).toBeTruthy();
  expect(
    within(statusFoot).getByRole("button", {
      name: "Steer Find limiter bypasses",
    }),
  ).toBeTruthy();
  expect(chatsRoles).toMatch(
    /\.chat-tray > \.chat-subagent-foot\s*\{[^}]*border-radius:\s*var\(--radius-panel\);[^}]*background:\s*var\(--surface\);/,
  );
});

test("Codex account whisper line shows only for a named account, never System login", async () => {
  await open({
    chat: chatState({
      id: "c1",
      title: "System Codex Chat",
      harness: { id: "codex", name: "Codex" },
    }),
    items: [],
  });
  expect(screen.queryByText(/Account:/)).toBeNull();
  expect(screen.queryByText(/System login/)).toBeNull();

  cleanup();
  await open({
    chat: chatState({
      id: "c2",
      title: "Work Codex Chat",
      harness: { id: "codex", name: "Codex" },
      codex_account: {
        id: "8a816453-4463-48ae-83da-3d2c52234f4a",
        name: "Work",
      },
    }),
    items: [],
  });
  expect(await screen.findByText("Account: Work")).toBeTruthy();
});

test("ArrowUp in an empty box focuses a waiting card first, otherwise recalls the last sent message as editable draft text", async () => {
  const sentMessages: TranscriptItem[] = [
    {
      id: "u1",
      at,
      kind: "user",
      text: "Check the retry loop",
      delivery: "delivered",
    },
    {
      id: "r1",
      at,
      kind: "response",
      text: "Looking at retries now.",
      state: "complete",
    },
    {
      id: "u2",
      at,
      kind: "user",
      text: "Keep timeouts under 5s",
      delivery: "delivered",
    },
    {
      id: "u3",
      at,
      kind: "user",
      text: "Draft that never sent",
      delivery: "not_sent",
    },
    {
      id: "u4",
      at,
      kind: "user",
      text: "",
      delivery: "delivered",
    },
  ];
  await open({
    chat: chatState({ id: "c1", title: "Recall Chat" }),
    items: sentMessages,
  });
  const box = screen.getByRole<HTMLTextAreaElement>("textbox", {
    name: /Codex$/,
  });
  expect(box.value).toBe("");
  fireEvent.keyDown(box, { key: "ArrowUp", shiftKey: true });
  expect(box.value).toBe("");
  fireEvent.keyDown(box, { key: "ArrowUp" });
  expect(box.value).toBe("Keep timeouts under 5s");

  // Once the box holds text, ArrowUp leaves the draft alone.
  fireEvent.change(box, { target: { value: "Keep timeouts under 3s" } });
  fireEvent.keyDown(box, { key: "ArrowUp" });
  expect(box.value).toBe("Keep timeouts under 3s");

  // When a waiting card is pending, ArrowUp focuses its first choice instead of recalling.
  cleanup();
  await open({
    chat: chatState({ id: "c2", title: "Waiting Chat", activity: "waiting" }),
    items: [...sentMessages.slice(0, 3), approval],
  });
  const waitingBox = screen.getByRole<HTMLTextAreaElement>("textbox", {
    name: /Codex$/,
  });
  waitingBox.focus();
  fireEvent.keyDown(waitingBox, { key: "ArrowUp" });
  expect(waitingBox.value).toBe("");
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Allow once" }),
  );
});

test("editing an earlier message branches into a new Chat, restores drafts on cancel, and recovers on failure (T-UB953)", async () => {
  const sourceChat = {
    chat: chatState({
      id: "source-1",
      title: "Payment retries",
      editable_message_ids: ["u2"],
    }),
    items: [
      {
        id: "u1",
        at,
        kind: "user" as const,
        text: "Original first",
        delivery: "delivered" as const,
        turn_id: "t1",
      },
      {
        id: "u2",
        at,
        kind: "user" as const,
        text: "Second prompt",
        delivery: "delivered" as const,
        turn_id: "t2",
        attachments: [
          {
            id: "att-1",
            name: "spec.txt",
            media_type: "text/plain",
          },
        ],
      },
      {
        id: "u-steer",
        at,
        kind: "user" as const,
        text: "Steer note",
        delivery: "delivered" as const,
        turn_id: "t2",
        steer: true,
      },
    ],
  };
  const client = createMockChatClient({ chats: [sourceChat] });
  const branchSpy = vi.spyOn(client, "branchFromMessage");
  let unreadable = false;
  client.sharedNotes = () =>
    unreadable ? Promise.reject(new Error("busy")) : Promise.resolve([]);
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
    await screen.findByRole("button", { name: /^Payment retries/ }),
  );
  await screen.findByRole("heading", { name: "Payment retries" });

  // Only eligible message u2 offers Edit.
  const editButtons = screen.getAllByRole("button", { name: "Edit message" });
  expect(editButtons).toHaveLength(1);

  // Type an unsent draft first, then start editing u2.
  const box = screen.getByRole<HTMLTextAreaElement>("textbox", {
    name: /Codex$/,
  });
  fireEvent.change(box, { target: { value: "My unsent draft" } });
  fireEvent.click(editButtons[0]!);

  expect(
    screen.getByText(
      "Sending starts a new Chat from here. This Chat and your files stay as they are.",
    ),
  ).toBeTruthy();
  expect(
    within(screen.getByRole("list", { name: "Kept attachments" })).getByText(
      "spec.txt",
    ),
  ).toBeTruthy();
  expect(screen.getByRole("button", { name: "Send in new Chat" })).toBeTruthy();
  const branchBox = screen.getByRole<HTMLTextAreaElement>("textbox", {
    name: /Codex$/,
  });
  expect(branchBox.value).toBe("Second prompt");

  // Canceling with X restores the unsent draft intact.
  fireEvent.click(screen.getByRole("button", { name: "Cancel editing" }));
  expect(
    screen.queryByText(
      "Sending starts a new Chat from here. This Chat and your files stay as they are.",
    ),
  ).toBeNull();
  expect(
    screen.getByRole<HTMLTextAreaElement>("textbox", { name: /Codex$/ }).value,
  ).toBe("My unsent draft");

  // Re-open Edit, simulate failure -> keeps edited text & kept attachments and shows reason in WaitingCard with Details toggle.
  // Its notes can't be read at first: nothing is sent without them.
  unreadable = true;
  fireEvent.click(screen.getByRole("button", { name: "Edit message" }));
  const editedBox = screen.getByRole<HTMLTextAreaElement>("textbox", {
    name: /Codex$/,
  });
  fireEvent.change(editedBox, { target: { value: "Second prompt edited" } });
  fireEvent.click(screen.getByRole("button", { name: "Send in new Chat" }));
  expect(await screen.findByText(/couldn’t be loaded/)).toBeTruthy();
  expect(branchSpy).not.toHaveBeenCalled();
  unreadable = false;
  await waitFor(() =>
    expect(
      screen.getByRole<HTMLButtonElement>("button", {
        name: "Send in new Chat",
      }).disabled,
    ).toBe(false),
  );
  branchSpy.mockRejectedValueOnce(
    new Error("workspace database error: Fork point unavailable"),
  );
  fireEvent.click(screen.getByRole("button", { name: "Send in new Chat" }));
  expect(await screen.findByText(/Fork point unavailable/)).toBeTruthy();
  const errorCard = screen.getByRole("alert");
  expect(errorCard.textContent).not.toContain("workspace database error:");
  fireEvent.click(within(errorCard).getByRole("button", { name: "Details" }));
  expect(errorCard.textContent).toContain(
    "workspace database error: Fork point unavailable",
  );
  expect(
    within(screen.getByRole("list", { name: "Kept attachments" })).getByText(
      "spec.txt",
    ),
  ).toBeTruthy();
  expect(
    screen.getByRole<HTMLTextAreaElement>("textbox", { name: /Codex$/ }).value,
  ).toBe("Second prompt edited");

  // Retry succeeds: opens new Chat with "Continues from Payment retries" back-link and ticketd note caption.
  fireEvent.click(screen.getByRole("button", { name: "Send in new Chat" }));
  const backLink = await screen.findByRole("button", {
    name: "Continues from Payment retries",
  });
  expect(
    screen.getByRole("button", {
      name: "With a note that files may have changed",
    }),
  ).toBeTruthy();
  expect(branchSpy).toHaveBeenLastCalledWith(
    expect.objectContaining({
      source_chat_id: "source-1",
      message_id: "u2",
      message: "Second prompt edited",
      source_attachment_ids: ["att-1"],
    }),
  );

  // Clicking "Continues from Payment retries" returns to the source Chat.
  fireEvent.click(backLink);
  await screen.findByRole("heading", { name: "Payment retries" });
  await waitFor(() => {
    expect(document.activeElement?.getAttribute("data-chat-search")).toBe("u2");
  });
});

test("partial branch failure surfaces send_error with Details and draft recovery, and archived Continues from preserves Archived scope", async () => {
  const archivedSource = {
    chat: chatState({
      id: "archived-src",
      title: "Archived retries",
      retention: "archived",
      editable_message_ids: ["u1"],
    }),
    items: [
      {
        id: "u1",
        at,
        kind: "user" as const,
        text: "Original archived prompt",
        delivery: "delivered" as const,
        turn_id: "t1",
      },
    ],
  };
  const client = createMockChatClient({ chats: [archivedSource] });
  const originalBranch = client.branchFromMessage!.bind(client);
  vi.spyOn(client, "branchFromMessage").mockImplementationOnce(
    async (input) => {
      const created = await originalBranch(input);
      return {
        ...created,
        send_error: "storage: could not queue first turn",
      };
    },
  );
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <TestReads>
          <ChatsView />
        </TestReads>
      </ChatProvider>
    </ChatClientContext>,
  );
  // Open Archived scope and select the source Chat.
  fireEvent.keyDown(screen.getByRole("button", { name: /^Chats/ }), {
    key: "Enter",
  });
  fireEvent.click(
    await screen.findByRole("menuitemradio", { name: "Archived Chats" }),
  );
  fireEvent.click(
    await screen.findByRole("button", { name: /^Archived retries/ }),
  );
  await screen.findByRole("heading", { name: "Archived retries" });

  fireEvent.click(screen.getByRole("button", { name: "Edit message" }));
  const box = screen.getByRole<HTMLTextAreaElement>("textbox", {
    name: /Codex$/,
  });
  fireEvent.change(box, { target: { value: "Edited archived prompt" } });
  fireEvent.click(screen.getByRole("button", { name: "Send in new Chat" }));

  const notice = await screen.findByRole("alert");
  expect(notice.textContent).toContain("Couldn’t send the first message");
  expect(notice.textContent).toContain("Could not queue first turn.");
  expect(notice.textContent).not.toContain("storage:");
  fireEvent.click(within(notice).getByRole("button", { name: "Details" }));
  expect(notice.textContent).toContain("storage: could not queue first turn");
  expect(
    screen.getByRole<HTMLTextAreaElement>("textbox", { name: /Codex$/ }).value,
  ).toBe("Edited archived prompt");

  // Following "Continues from Archived retries" keeps the Archived list scope.
  const backLink = screen.getByRole("button", {
    name: "Continues from Archived retries",
  });
  fireEvent.click(backLink);
  await screen.findByRole("heading", { name: "Archived retries" });
  expect(screen.getByRole("button", { name: "Archived Chats" })).toBeTruthy();
});

test("connector approval shows the exact input and a quick second choice cannot answer the next request", async () => {
  const change: Extract<TranscriptItem, { kind: "request" }> = {
    id: "change-1",
    at,
    kind: "request",
    request: "approval",
    title: "An agent in this Chat wants to update a note in Notion",
    options: [
      { id: "allow", label: "Allow once" },
      {
        id: "always_allow",
        label: "Always allow “Change a page” in Chats",
      },
      { id: "deny", label: "Decline" },
    ],
    free_text: false,
    state: "pending",
    connector_approval: {
      connector: "notion",
      service: "Notion",
      place: "Launch checklist (launch)",
      before: null,
      preview: {
        kind: "comparison",
        passages: [
          { before: "Prior note", after: "New note\nWith line breaks" },
        ],
      },
      exact: JSON.stringify(
        { id: "launch", text: "New note\nWith line breaks" },
        null,
        2,
      ),
    },
  };
  const renderDock = (
    requests: Extract<TranscriptItem, { kind: "request" }>[],
  ) => (
    <ChatClientContext value={client}>
      <ActivityDock
        chat={chat}
        requests={requests}
        onAnswer={answer}
        questionDrafts={drafts}
        onLeave={() => {}}
      />
    </ChatClientContext>
  );
  const chat = chatState({ id: "c1", title: "Demo Chat", activity: "waiting" });
  const client = createMockChatClient();
  const drafts = new QuestionDrafts();
  const answer = vi.fn(async () => {});
  const next = {
    ...change,
    id: "change-2",
    title: "Delete a note",
    options: change.options.filter((option) => option.id !== "always_allow"),
  };
  const view = render(renderDock([change, next]));
  const service = within(
    screen.getByRole("heading", { name: change.title }),
  ).getByText("Notion");
  expect(service.querySelector("svg[aria-hidden=true]")).toBeTruthy();
  expect(screen.getByText("Launch checklist (launch)")).toBeTruthy();
  const removed = () =>
    document.querySelector(".chat-connector-approval del")?.textContent;
  expect(removed()).toBe("Removed: Prior");
  fireEvent.click(screen.getByRole("radio", { name: "Exact text" }));
  expect(
    screen.getAllByRole("definition").map((value) => value.textContent),
  ).toEqual(["launch", "New note\nWith line breaks"]);
  fireEvent.click(screen.getByRole("radio", { name: "Preview" }));
  expect(removed()).toBe("Removed: Prior");
  expect(screen.queryByRole("definition")).toBeNull();
  const user = userEvent.setup();
  screen.getByRole("radio", { name: "Exact text" }).focus();
  await user.tab();
  expect(document.activeElement).toBe(
    screen.getByRole("region", { name: "Proposed input" }),
  );

  const grant = screen.getByRole("button", {
    name: "Always allow “Change a page” in Chats",
  });
  expect(grant.getAttribute("aria-keyshortcuts")).toBe("2");
  fireEvent.keyDown(grant, { key: "2" });
  expect(answer).toHaveBeenCalledExactlyOnceWith("change-1", {
    option_id: "always_allow",
  });

  view.rerender(renderDock([next]));
  const title = await screen.findByRole("heading", { name: next.title });
  expect(screen.queryByRole("button", { name: /Always allow/ })).toBeNull();
  fireEvent.keyDown(title, { key: "2", repeat: true });
  fireEvent.click(screen.getByRole("button", { name: /Decline/ }), {
    detail: 2,
  });
  expect(answer).toHaveBeenCalledTimes(1);

  // Let the same physical choice settle before invoking a keyboard shortcut again.
  await waitFor(() => {
    fireEvent.keyDown(title, { key: "2" });
    expect(answer).toHaveBeenLastCalledWith("change-2", { option_id: "deny" });
  });
  expect(answer).toHaveBeenCalledTimes(2);
});

test.each([
  ["1", "allow"],
  ["2", "deny"],
])(
  "a delete decision shows the irreversible action and sends shortcut %s",
  async (shortcut, option_id) => {
    const request: Extract<TranscriptItem, { kind: "request" }> = {
      id: "delete-note",
      at,
      kind: "request",
      request: "approval",
      title: "Codex wants to delete a note in Notion",
      options: [
        { id: "allow", label: "Allow once" },
        { id: "deny", label: "Decline" },
      ],
      free_text: false,
      state: "pending",
      connector_approval: {
        connector: "notion",
        service: "Notion",
        place: "Launch checklist",
        before: null,
        preview: { kind: "delete" },
        exact: '{"page_id":"launch"}',
      },
    };
    const answer = vi.fn(async () => {});
    render(
      <ChatClientContext value={createMockChatClient()}>
        <ActivityDock
          chat={chatState({
            id: "c1",
            title: "Demo Chat",
            activity: "waiting",
          })}
          requests={[request]}
          onAnswer={answer}
          questionDrafts={new QuestionDrafts()}
          onLeave={() => {}}
        />
      </ChatClientContext>,
    );

    expect(screen.getByRole("note").textContent).toBe(
      "Notion can’t undo this.",
    );
    expect(screen.getByRole("definition").textContent).toBe("launch");
    const remove = screen.getByRole("button", {
      name: "Delete the note",
      description: "Notion can’t undo this.",
    });
    const decline = screen.getByRole("button", { name: "Decline" });
    expect(remove).toHaveProperty("type", "button");
    expect(remove.getAttribute("data-variant")).toBe("destructive");
    expect(remove.getAttribute("aria-keyshortcuts")).toBe("1");
    expect(decline.getAttribute("aria-keyshortcuts")).toBe("2");
    const footer = remove.closest<HTMLElement>(
      '[data-slot="approval-footer"]',
    )!;
    expect(footer.hasAttribute("data-connector-choices")).toBe(true);
    expect(within(footer).getAllByRole("button")).toEqual([remove, decline]);
    remove.focus();
    await userEvent.setup().tab();
    expect(document.activeElement).toBe(decline);
    fireEvent.keyDown(decline, { key: shortcut });
    expect(answer).toHaveBeenCalledExactlyOnceWith("delete-note", {
      option_id,
    });
  },
);

test("a waiting edit approval shows the first changed lines and opens the full proposal", async () => {
  const proposed: TranscriptItem = {
    ...approval,
    title: "Codex wants to edit",
    subject: "Revise notes.txt",
    proposed_edits: [
      {
        path: "notes.txt",
        binary: false,
        change: "added",
        hunks: [
          {
            old_start: 0,
            old_count: 0,
            new_start: 1,
            new_count: 10,
            lines: Array.from({ length: 10 }, (_, i) => ({
              kind: "add",
              text: `Proposed line ${i + 1}`,
            })),
          },
        ],
      },
    ],
  };
  await open({
    chat: chatState({ id: "c1", title: "Demo Chat", activity: "waiting" }),
    items: [proposed],
  });
  const preview = screen.getByRole("region", { name: "Proposed edit preview" });
  expect(within(preview).getByText(/Proposed line 1$/)).toBeTruthy();
  expect(within(preview).getByText("1", { exact: true })).toBeTruthy();
  expect(screen.getByText("10 lines to add, 0 to remove")).toBeTruthy();
  expect(screen.queryByText(/Proposed line 10$/)).toBeNull();
  expect(screen.getByText("2 more changed lines")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Open in tab" }));
  expect(await screen.findByText(/Proposed line 10/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Deny" }));
  expect(
    await screen.findByText("This approval is no longer waiting."),
  ).toBeTruthy();
  expect(screen.queryByText(/Proposed line 10/)).toBeNull();
});

test("a waiting edit with no proposed text explains why there is no preview and can still be denied", async () => {
  const proposed = {
    ...approval,
    title: "Codex wants to edit",
    proposed_edits: [],
  };
  await open({
    chat: chatState({ id: "c1", title: "Demo Chat", activity: "waiting" }),
    items: [proposed],
  });
  expect(
    screen.getByText("The agent app did not provide a complete edit preview."),
  ).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Open in tab" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Deny" }));
  await waitFor(() =>
    expect(screen.queryByRole("button", { name: "Deny" })).toBeNull(),
  );
});
