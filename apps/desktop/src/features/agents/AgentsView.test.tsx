// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { AgentsView } from "@/features/agents/AgentsView";
import type { Agent, AgentHome } from "@/features/agents/client";
import { ChatClientContext } from "@/features/chats/client";
import { ChatProvider } from "@/features/chats/ChatProvider";
import {
  chatState,
  createMockChatClient,
  type MockChatClient,
} from "@/features/chats/mock-client";
import { TestReads } from "@/lib/workspace-reads/testing";
import { bridgeDefault } from "@/test/bridge-defaults";

const bridge = vi.hoisted(() => ({
  agents: [] as unknown[],
  home: {} as Record<string, unknown>,
  proposals: [] as unknown[],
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
  bridge.calls = [];
});
afterEach(() => {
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
    await within(
      await screen.findByRole("list", { name: "Saved Agents" }),
    ).findByRole("button", { name: /Scout/ }),
  );

test("a directory row opens the Home Chat, and its first message starts it", async () => {
  show();
  await openScout();

  expect(
    await screen.findByRole("heading", { name: "Message Scout" }),
  ).toBeTruthy();
  const box = screen.getByRole("textbox", {
    name: "Describe a task or ask a question",
  });
  fireEvent.change(box, { target: { value: "Where is the limiter?" } });
  const send = screen.getByRole("button", { name: "Start Chat" });
  await waitFor(() => expect(send.hasAttribute("disabled")).toBe(false));
  fireEvent.click(send);

  await waitFor(() => expect(client.created).toHaveLength(1));
  expect(client.created[0]).toMatchObject({
    harness_id: "claude-code",
    message: "Where is the limiter?",
    home: { agent_id: "a1", replaces: null },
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
  fireEvent.click(await screen.findByRole("button", { name: "Context" }));
  fireEvent.click(await screen.findByRole("checkbox", { name: memory.body }));
  fireEvent.change(
    screen.getByRole("textbox", { name: "Describe a task or ask a question" }),
    { target: { value: "Where is the limiter?" } },
  );
  const send = screen.getByRole("button", { name: "Start Chat", hidden: true });
  await waitFor(() => expect(send.hasAttribute("disabled")).toBe(false));
  fireEvent.click(send);

  await waitFor(() => expect(client.created).toHaveLength(1));
  expect(client.created[0]?.home).toMatchObject({ excluded: [memory.id] });
});

test("the profile control shows Runs with and names the Automations a save reaches", async () => {
  show();
  await openScout();
  fireEvent.click(await screen.findByRole("button", { name: "Scout profile" }));

  expect(await screen.findByLabelText("Runs with")).toBeTruthy();
  expect(screen.queryByText(/Also changes/)).toBeNull();
  await waitFor(() =>
    expect(bridge.calls.map(([command]) => command)).toContain(
      "automation_agent_list",
    ),
  );
  fireEvent.change(screen.getByLabelText("Instructions"), {
    target: { value: "Be briefer." },
  });
  expect(
    await screen.findByText("Also changes Morning triage from its next run."),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Save" }));

  await waitFor(() =>
    expect(bridge.calls).toContainEqual([
      "agent_update",
      { id: "a1", changes: { instructions: "Be briefer." } },
    ]),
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
    await screen.findByRole("heading", { name: "Message Scout" }),
  ).toBeTruthy();
});

test("the profile saves which Agents it may ask for advice", async () => {
  bridge.agents = [scout, { ...scout, id: "a2", name: "Payments" }];
  show();
  await openScout();
  fireEvent.click(await screen.findByRole("button", { name: "Scout profile" }));

  const advisers = await screen.findByRole("group", {
    name: "Can ask for advice",
  });
  fireEvent.click(within(advisers).getByRole("checkbox", { name: "Payments" }));
  expect(
    within(advisers).queryByRole("checkbox", { name: "Scout" }),
  ).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Save" }));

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
    await screen.findByRole("heading", { name: "Change Scout" }),
  ).toBeTruthy();
});
