// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { AgentsView } from "@/features/agents/AgentsView";
import { LONG_LIST } from "@/features/agents/Requests";
import { SETTLE_MS } from "@/features/agents/use-deliberate-press";
import type { Agent, AgentHome } from "@/features/agents/client";
import { ChatClientContext } from "@/features/chats/client";
import {
  rememberedPick,
  rememberPick,
} from "@/features/chats/harness-selection";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { DocumentNavigation } from "@/features/documents/navigation";
import {
  chatState,
  createMockChatClient,
  HARNESS_OPTIONS,
  type MockChatClient,
} from "@/features/chats/mock-client";
import { TestReads } from "@/lib/workspace-reads/testing";
import { bridgeDefault } from "@/test/bridge-defaults";

const bridge = vi.hoisted(() => ({
  agents: [] as unknown[],
  home: {} as Record<string, unknown>,
  proposals: [] as unknown[],
  agentChats: [] as unknown[],
  work: [] as unknown[],
  calls: [] as [string, unknown][],
}));

vi.mock("@tauri-apps/api/core", () => {
  return {
    invoke: async (command: string, args: never) => {
      bridge.calls.push([command, args]);
      if (command === "agent_list") return bridge.agents;
      if (command === "agent_memory_list") return [];
      if (command === "agent_home") return bridge.home;
      if (command === "proposal_list") return bridge.proposals;
      if (command === "agent_chats") return bridge.agentChats;
      if (command === "agent_work") return bridge.work;
      if (command === "automation_agent_delete") {
        bridge.agents = [];
        return null;
      }
      if (command === "agent_update") {
        const agent = bridge.agents[0] as Agent;
        return {
          agent: { ...agent, ...(args as { changes: object }).changes },
          automations: ["Morning triage"],
          unattended_kept: null,
        };
      }
      if (command === "automation_agent_list")
        return [
          {
            id: "a1",
            name: "Scout",
            harness: "claude-code",
            model: null,
            instructions: "",
            tools: {
              read_files: true,
              edit_files: false,
              run_commands: false,
              any_command: false,
              allowed_commands: [],
              use_web: false,
            },
            turn_limit: 20,
            time_limit_minutes: 30,
            used_by: ["Morning triage"],
          },
        ];
      return command === "workspace_change_token"
        ? 1
        : bridgeDefault(command, args);
    },
  };
});

Element.prototype.scrollIntoView = () => {};
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Object.defineProperty(window, "matchMedia", {
  value: () => ({
    matches: false,
    addEventListener() {},
    removeEventListener() {},
  }),
});

const scout: Agent = {
  id: "a1",
  name: "Scout",
  handle: "scout",
  handle_ambiguous: false,
  avatar: "",
  description: "Finds things",
  instructions: "Be brief.",
  preferences: "",
  runs_with: { harness: "claude-code", model: null },
  advisers: [],
};
const noHome: AgentHome = {
  chat_id: null,
  chat_harness: null,
  earlier_chat_ids: [],
};

let client: MockChatClient;
beforeEach(() => {
  client = createMockChatClient();
  bridge.agents = [scout];
  bridge.home = noHome;
  bridge.proposals = [];
  bridge.agentChats = [];
  bridge.work = [];
  bridge.calls = [];
});
afterEach(() => {
  vi.restoreAllMocks();
  cleanup();
  localStorage.clear();
});

const show = () =>
  render(
    <TestReads>
      <ChatClientContext value={client}>
        <ChatProvider>
          <AgentsView />
        </ChatProvider>
      </ChatClientContext>
    </TestReads>,
  );

const openScout = async () =>
  fireEvent.click(
    await screen.findByRole("button", { name: "Start Chat with Scout @scout" }),
  );

const editScout = async () => {
  fireEvent.click(
    await screen.findByRole("button", { name: "View profile for @scout" }),
  );
  fireEvent.click(await screen.findByRole("button", { name: "Edit profile" }));
};

test("a directory row opens the Home Chat, and its first message starts it", async () => {
  show();
  await openScout();

  const box = await screen.findByRole("textbox", { name: "Message Scout…" });
  fireEvent.change(box, { target: { value: "Where is the limiter?" } });
  const send = screen.getByRole("button", { name: "Send" });
  await waitFor(() => expect(send.hasAttribute("disabled")).toBe(false));
  fireEvent.click(send);

  await waitFor(() => expect(client.created).toHaveLength(1));
  expect(client.created[0]).toMatchObject({
    harness_id: "claude-code",
    message: "Where is the limiter?",
    home: { agent_id: "a1", replaces: null },
  });
});

test("a new Home Chat introduces the Agent, and a starter waits unsent in the box", async () => {
  show();
  await openScout();
  expect(await screen.findByText("Finds things")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Find a decision" }));

  const box = screen.getByRole<HTMLTextAreaElement>("textbox", {
    name: "Message Scout…",
  });
  await waitFor(() => expect(box.value).toBe("Find the decision about "));
  expect(client.created).toHaveLength(0);
});

test("Home uses the remembered harness settings when the Agent has no saved model", async () => {
  const saved = { model: "sonnet", effort: "high", permission: "acceptEdits" };
  rememberPick("claude-code", saved);
  show();
  await openScout();

  const box = await screen.findByRole("textbox", { name: "Message Scout…" });
  fireEvent.change(box, { target: { value: "Review the limiter" } });
  expect(
    await screen.findByRole("button", { name: /Claude Code, model Sonnet/ }),
  ).toBeTruthy();
  expect(
    screen.getByRole("button", { name: "Permissions: Accept edits" }),
  ).toBeTruthy();
  const send = screen.getByRole("button", { name: "Send" });
  await waitFor(() => expect(send).toHaveProperty("disabled", false));
  fireEvent.click(send);

  await waitFor(() => expect(client.created).toHaveLength(1));
  expect(client.created[0]).toMatchObject({
    ...saved,
    harness_id: "claude-code",
    home: { agent_id: scout.id, replaces: null },
  });
  expect(rememberedPick("claude-code")).toEqual(saved);
});

test("the first Home message uses the chosen settings on the Agent's saved harness", async () => {
  const user = userEvent.setup();
  show();
  await openScout();
  const box = await screen.findByRole<HTMLTextAreaElement>("textbox", {
    name: "Message Scout…",
  });
  await user.type(box, "Check the limiter");
  await user.click(
    await screen.findByRole("button", { name: /Claude Code, model Opus/ }),
  );
  const models = screen.getByRole("dialog", { name: "Harness and model" });
  expect(screen.getByRole("img", { name: "Sending to Scout" })).toBeTruthy();
  await user.type(
    within(models).getByRole("textbox", { name: "Search models" }),
    "Sonnet{Enter}{Escape}",
  );
  expect(document.activeElement).toBe(box);
  expect(box.value).toBe("Check the limiter");

  await user.click(
    screen.getByRole("button", { name: "Permissions: Ask before edits" }),
  );
  await user.click(
    await screen.findByRole("menuitemradio", { name: /Accept edits/ }),
  );
  await user.click(screen.getByRole("button", { name: "Send" }));
  await waitFor(() => expect(client.created).toHaveLength(1));
  expect(client.created[0]).toMatchObject({
    harness_id: "claude-code",
    message: "Check the limiter",
    model: "sonnet",
    permission: "acceptEdits",
    home: { agent_id: scout.id, replaces: null },
  });
  fireEvent.click(screen.getByRole("button", { name: "View Agent profile" }));
  expect(await screen.findByText("Claude Code", { exact: true })).toBeTruthy();
  expect(bridge.calls.some(([command]) => command === "agent_update")).toBe(
    false,
  );
});

test("a first Home Chat can still start on an explicitly chosen harness", async () => {
  show();
  await openScout();
  const box = await screen.findByRole("textbox", { name: "Message Scout…" });
  fireEvent.change(box, { target: { value: "Check with Codex" } });
  fireEvent.click(
    await screen.findByRole("button", { name: /Claude Code, model Opus/ }),
  );
  fireEvent.click(screen.getByRole("tab", { name: "Codex" }));
  await screen.findByRole("radio", { name: /GPT-5\.5 Codex/ });
  fireEvent.keyDown(screen.getByRole("textbox", { name: "Search models" }), {
    key: "Escape",
  });
  const send = screen.getByRole("button", { name: "Send" });
  await waitFor(() => expect(send).toHaveProperty("disabled", false));
  fireEvent.click(send);
  await waitFor(() => expect(client.created).toHaveLength(1));
  expect(client.created[0]).toMatchObject({
    harness_id: "codex",
    message: "Check with Codex",
    home: { agent_id: scout.id, replaces: null },
  });
});

test("the first words of a Home Chat show saved memory and leave out what is unticked", async () => {
  const memory = {
    id: "memory:m1",
    version: "1",
    kind: "memory" as const,
    body: "Limits are per account.",
  };
  client.previewContext = async () => [memory];
  show();
  await openScout();
  fireEvent.keyDown(
    await screen.findByRole("button", { name: "Attach a source" }),
    { key: "Enter" },
  );
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "What this message sends" }),
  );
  fireEvent.click(await screen.findByRole("checkbox", { name: memory.body }));
  fireEvent.change(screen.getByRole("textbox", { name: "Message Scout…" }), {
    target: { value: "Where is the limiter?" },
  });
  const send = screen.getByRole("button", { name: "Send", hidden: true });
  await waitFor(() => expect(send.hasAttribute("disabled")).toBe(false));
  fireEvent.click(send);

  await waitFor(() => expect(client.created).toHaveLength(1));
  expect(client.created[0]?.home).toMatchObject({ excluded: [memory.id] });
});

test("the profile shows Runs with and names the Automations a save reaches", async () => {
  show();
  await editScout();

  expect(await screen.findByLabelText("Instructions")).toBeTruthy();
  expect(screen.queryByText(/Applies to/)).toBeNull();
  await waitFor(() =>
    expect(bridge.calls.map(([command]) => command)).toContain(
      "automation_agent_list",
    ),
  );
  fireEvent.change(screen.getByLabelText("Instructions"), {
    target: { value: "Be briefer." },
  });
  expect(
    await screen.findByText("Unsaved changes · Applies to Morning triage"),
  ).toBeTruthy();
  // Access edits the same profile and names the Automation before any edit.
  fireEvent.click(screen.getByRole("tab", { name: "Access" }));
  expect(await screen.findByLabelText("Runs with")).toBeTruthy();
  expect(screen.getByText("Morning triage")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Save profile" }));

  await waitFor(() =>
    expect(bridge.calls).toContainEqual([
      "agent_update",
      { id: "a1", changes: { instructions: "Be briefer." } },
    ]),
  );
});

test("a deleted Agent leaves the directory without waiting for the change poll", async () => {
  show();
  await editScout();
  fireEvent.keyDown(
    await screen.findByRole("button", { name: "Agent actions" }),
    { key: "Enter" },
  );
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Delete Agent…" }),
  );
  fireEvent.click(await screen.findByRole("button", { name: "Delete Agent" }));

  // Back in the directory, then gone from it.
  await screen.findByRole("button", { name: "New Agent" });
  await waitFor(() =>
    expect(
      screen.queryByRole("button", { name: "Start Chat with Scout @scout" }),
    ).toBeNull(),
  );
});

test("a running Home Chat keeps its recipient and marks a permission held for the next Turn", async () => {
  const { permission } = HARNESS_OPTIONS.find(
    (harness) => harness.harness_id === "claude-code",
  )!;
  client = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "c1",
          title: "Scout",
          harness: { id: "claude-code", name: "Claude Code" },
          activity: "working",
          settings: { permission: { ...permission!, current: "default" } },
        }),
      },
    ],
  });
  const change = vi.spyOn(client, "changeSetting");
  bridge.home = {
    chat_id: "c1",
    chat_harness: "claude-code",
    earlier_chat_ids: [],
  };
  show();
  await openScout();
  expect(
    await screen.findByRole("img", { name: "Sending to Scout" }),
  ).toBeTruthy();
  const model = screen.getByRole("button", { name: "Claude Code" });
  fireEvent.click(model);
  // A Home Chat can switch Harness like any other.
  expect(await screen.findByRole("tablist", { name: "Harness" })).toBeTruthy();
  fireEvent.keyDown(screen.getByRole("textbox", { name: "Search models" }), {
    key: "Escape",
  });
  fireEvent.keyDown(
    screen.getByRole("button", { name: "Permissions: Ask before edits" }),
    { key: "Enter" },
  );
  fireEvent.click(
    await screen.findByRole("menuitemradio", { name: /^Accept edits/ }),
  );
  expect(
    await screen.findByRole("button", {
      name: "Permissions: Accept edits, applies on the next turn",
    }),
  ).toBeTruthy();
  expect(change).toHaveBeenCalledExactlyOnceWith(
    "c1",
    "permission",
    "acceptEdits",
  );
});

test("a Home Chat on another Chat app is kept until the person reviews its successor", async () => {
  client = createMockChatClient({
    chats: [{ chat: chatState({ id: "c1", title: "Scout" }) }],
  });
  bridge.agents = [{ ...scout, runs_with: { harness: "codex", model: null } }];
  bridge.home = {
    chat_id: "c1",
    chat_harness: "claude-code",
    earlier_chat_ids: [],
  };
  show();
  await openScout();

  fireEvent.click(
    await screen.findByRole("button", { name: "Start a new Home Chat" }),
  );
  expect(
    screen.getByRole("heading", { name: "Start a new Home Chat?" }),
  ).toBeTruthy();
  expect(screen.getByText("Be brief.")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Continue" }));

  expect(
    await screen.findByRole("textbox", { name: "Message Scout…" }),
  ).toBeTruthy();
});

test("the profile saves which Agents it may ask for advice", async () => {
  bridge.agents = [
    scout,
    { ...scout, id: "a2", name: "Payments", handle: "payments" },
  ];
  show();
  await editScout();

  fireEvent.click(await screen.findByRole("tab", { name: "Access" }));
  const advisers = await screen.findByRole("group", { name: "Other Agents" });
  // Everyone but Scout, whose profile this is.
  expect(within(advisers).getAllByRole("checkbox")).toHaveLength(1);
  fireEvent.click(within(advisers).getByRole("checkbox"));
  fireEvent.click(screen.getByRole("button", { name: "Save profile" }));

  await waitFor(() =>
    expect(bridge.calls).toContainEqual([
      "agent_update",
      { id: "a1", changes: { advisers: ["a2"] } },
    ]),
  );
});

test("a waiting suggestion is offered above the Agents and opens for review", async () => {
  bridge.proposals = [
    {
      id: "p1",
      change: {
        kind: "agent",
        agent_id: "a1",
        changes: { instructions: "Be briefer." },
      },
      note: "",
      proposed_by: null,
      state: "pending",
      created_at: "2026-12-22T10:00:00.000Z",
    },
  ];
  show();

  fireEvent.click(await screen.findByRole("button", { name: "1 suggestion" }));

  expect(
    await screen.findByRole("heading", { name: "Update instructions" }),
  ).toBeTruthy();
});

async function waitingChat() {
  client = createMockChatClient({
    chats: [{ chat: chatState({ id: "c1", title: "Limits" }) }],
  });
  const [summary] = await client.listChats("active");
  client.listChats = async () => [
    {
      ...summary!,
      needs_you: true,
      status: {
        rank: "question",
        word: "Question",
        label: "Question",
        detail: "Which limit?",
        unseen: false,
      },
    },
  ];
  bridge.agentChats = [
    {
      agent_id: "a1",
      name: "Scout",
      harness: "claude-code",
      chat_ids: ["c1"],
      responsible_for: [],
    },
  ];
}

test("a long directory lists an Agent whose Chat waits under Needs you", async () => {
  await waitingChat();
  bridge.agents = [
    scout,
    ...Array.from({ length: 8 }, (_, index) => ({
      ...scout,
      id: `b${index}`,
      name: `Other ${index}`,
      handle: `other${index}`,
    })),
  ];
  show();

  const waiting = await screen.findByRole("list", { name: "Needs you" });
  expect(within(waiting).getByText("Which limit?")).toBeTruthy();
  expect(
    within(waiting).getByRole("button", { name: "Open Scout @scout" }),
  ).toBeTruthy();
});

test("a short directory stays flat and shows what waits in Recent work", async () => {
  await waitingChat();
  show();

  const recent = await screen.findByRole("list", { name: "Recent work" });
  expect(within(recent).getByText("Question")).toBeTruthy();
  expect(screen.queryByRole("list", { name: "Needs you" })).toBeNull();
  expect(screen.getByText("Finds things")).toBeTruthy();
});

test("finding an Agent filters by name, handle and job", async () => {
  bridge.agents = [
    scout,
    { ...scout, id: "a2", name: "Payments", handle: "pay", description: "" },
  ];
  show();
  const find = await screen.findByRole("searchbox", { name: "Find an Agent" });

  fireEvent.change(find, { target: { value: "@pay" } });
  expect(screen.queryByText("Finds things")).toBeNull();

  fireEvent.change(find, { target: { value: "nobody" } });
  expect(screen.getByText("No matching Agents")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Show all" }));
  expect(screen.getByText("Finds things")).toBeTruthy();
});

test("an idea on the Overview waits unsent in the Agent's composer", async () => {
  show();
  fireEvent.click(
    await screen.findByRole("button", { name: "View profile for @scout" }),
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "Find a decision" }),
  );

  const box = await screen.findByRole("textbox", { name: "Message Scout…" });
  await waitFor(() =>
    expect(box.textContent || (box as HTMLTextAreaElement).value).toContain(
      "Find the decision about",
    ),
  );
  expect(client.created).toHaveLength(0);
});

/** `count` Chats of Scout that each wait for the same kind of approval. */
async function waiting(count: number) {
  const ids = Array.from({ length: count }, (_, index) => `c${index + 1}`);
  client = createMockChatClient({
    chats: ids.map((id) => ({
      chat: chatState({ id, title: `Limits ${id}` }),
      items: [
        {
          id: `r-${id}`,
          at: "2026-12-20T10:00:00Z",
          kind: "request",
          request: "approval",
          title: "Scout wants to run a command",
          command: "one\ntwo\nthree\nfour\nfive\nsix",
          options: [
            { id: "allow", label: "Allow once", approval_scope: "allow_once" },
            { id: "deny", label: "Deny", approval_scope: "deny_once" },
          ],
          free_text: false,
          state: "pending",
        },
      ],
    })),
  });
  const summaries = await client.listChats("active");
  client.listChats = async () =>
    summaries.map((summary) => ({
      ...summary,
      needs_you: true,
      status: {
        rank: "approval",
        word: "Approval needed",
        label: "Approval needed",
        detail: null,
        unseen: false,
      },
    }));
  bridge.agentChats = [
    {
      agent_id: "a1",
      name: "Scout",
      harness: "claude-code",
      chat_ids: ids,
      responsible_for: [],
    },
  ];
  show();
  fireEvent.click(await screen.findByRole("button", { name: "Requests" }));
}

test("a short list of requests is answered in the Chat", async () => {
  await waiting(LONG_LIST);

  expect(
    await screen.findByRole("button", { name: "Review in Chat" }),
  ).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Allow once" })).toBeNull();
});

test("a long list answers a plain approval where it is shown", async () => {
  await waiting(LONG_LIST + 1);
  const answer = vi.spyOn(client, "answer");

  fireEvent.click(
    await screen.findByRole("button", { name: "Show 1 more line" }),
  );
  const current = () =>
    document.querySelector(".agent-request[aria-current] strong")?.textContent;
  const answered = current();
  fireEvent.click(screen.getByRole("button", { name: "Allow once" }));

  await waitFor(() =>
    expect(answer).toHaveBeenCalledExactlyOnceWith(
      expect.any(String),
      expect.any(String),
      { option_id: "allow" },
    ),
  );

  // The next one that needs the person opens, takes the focus and is told.
  await waitFor(() => expect(current()).not.toBe(answered));
  expect(screen.getByRole("status").textContent).toBe(
    `Sent “Allow once” for ${answered}.`,
  );
  expect(document.activeElement).toBe(
    screen.getByRole("heading", { level: 1 }),
  );
});

/** Answers the first of a long list and waits for the next one to open. */
async function answerFirst() {
  let time = 0;
  vi.spyOn(performance, "now").mockImplementation(() => time);
  await waiting(LONG_LIST + 1);
  const answer = vi.spyOn(client, "answer");
  await screen.findByRole("button", { name: "Allow once" });
  const before = screen.getByRole("heading", { level: 1 });
  fireEvent.click(screen.getByRole("button", { name: "Allow once" }));
  await waitFor(() => {
    const heading = screen.getByRole("heading", { level: 1 });
    expect(heading).not.toBe(before);
    expect(document.activeElement).toBe(heading);
  });
  const next = await screen.findByRole("button", { name: "Allow once" });
  return { answer, next, wait: (ms: number) => (time += ms) };
}

test("a double click answers one request only", async () => {
  const { answer, next, wait } = await answerFirst();

  // The second click of the pair, however late it lands.
  wait(SETTLE_MS * 2);
  fireEvent.pointerDown(next);
  fireEvent.click(next, { detail: 2 });
  expect(answer).toHaveBeenCalledOnce();
});

test("two quick clicks at the same spot answer one request only", async () => {
  const { answer, next, wait } = await answerFirst();

  wait(SETTLE_MS - 1);
  fireEvent.pointerDown(next);
  fireEvent.click(next, { detail: 1 });
  // Nor a click that did not begin on this button.
  wait(SETTLE_MS);
  fireEvent.click(next, { detail: 1 });
  expect(answer).toHaveBeenCalledOnce();
});

test("a repeated Enter answers one request only", async () => {
  const { answer, next, wait } = await answerFirst();

  wait(SETTLE_MS * 2);
  expect(fireEvent.keyDown(next, { key: "Enter", repeat: true })).toBe(false);
  fireEvent.click(next);
  expect(answer).toHaveBeenCalledOnce();
});

test("a deliberate press on the next request answers it", async () => {
  const { answer, next, wait } = await answerFirst();

  wait(SETTLE_MS);
  fireEvent.keyDown(next, { key: "Enter" });
  fireEvent.click(next);
  await waitFor(() => expect(answer).toHaveBeenCalledTimes(2));
});

test("a press from assistive technology answers once the buttons have settled", async () => {
  const { answer, next, wait } = await answerFirst();

  wait(SETTLE_MS - 1);
  fireEvent.click(next, { detail: 0 });
  expect(answer).toHaveBeenCalledOnce();
  wait(1);
  fireEvent.click(next, { detail: 0 });
  await waitFor(() => expect(answer).toHaveBeenCalledTimes(2));
});

test("an answered discussion question opens its discussion", async () => {
  const openDocument = vi.fn();
  client = createMockChatClient({
    chats: [{ chat: chatState({ id: "c1", title: "Payment retries" }) }],
  });
  bridge.agentChats = [
    {
      agent_id: "a1",
      name: "Scout",
      harness: "claude-code",
      chat_ids: ["c1"],
      responsible_for: [],
    },
  ];
  bridge.work = [
    {
      request: {
        id: "q1",
        discussion_id: "d1",
        agent_id: "a1",
        agent_name: "Scout",
        chat_id: "c1",
        question_entry_id: "e1",
        answer_entry_id: "e2",
        message_id: "m1",
        state: "answered",
        resumable: false,
        paused: false,
      },
      question: "Is this safe?",
      asked_at: "2026-09-01T10:00:00Z",
      source: { kind: "document", id: "doc-1" },
      title: "Payment retries",
      ticket_reference: null,
      passage: null,
    },
  ];
  render(
    <TestReads>
      <ChatClientContext value={client}>
        <ChatProvider>
          <DocumentNavigation value={openDocument}>
            <AgentsView route={{ page: "requests" }} />
          </DocumentNavigation>
        </ChatProvider>
      </ChatClientContext>
    </TestReads>,
  );

  fireEvent.click(
    await screen.findByRole("button", { name: "Open discussion" }),
  );

  expect(openDocument).toHaveBeenCalledWith("doc-1");

  fireEvent.click(
    screen.getByRole("button", { name: "Open discussion: Payment retries" }),
  );
  expect(openDocument).toHaveBeenCalledTimes(2);
});
