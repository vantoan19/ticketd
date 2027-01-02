// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import {
  ChatClientContext,
  unavailableChatClient,
  type ChatClient,
} from "@/features/chats/client";
import { ticketAgentSchema } from "@/features/chats/ticket-agents";
import { ChatFeatureContext } from "@/features/chats/use-chats";
import type { Ticket } from "@/lib/api/client";
import { TestReads } from "@/lib/workspace-reads/testing";
import { bridgeDefault } from "@/test/bridge-defaults";
import { AgentPicker } from "./AgentPicker";
import { AgentStart } from "./AgentStart";

window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

const calls = vi.hoisted(() => [] as [string, Record<string, unknown>][]);
const assigned = {
  id: "folio",
  name: "Folio",
  handle: "folio",
  avatar: "",
  available: true,
};
const ticket = (agent?: Ticket["assigned_agent"]) =>
  ({
    id: "t1",
    reference: "T-KQ1",
    project_id: "p1",
    assigned_agent: agent,
  }) as Ticket;

vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (command: string, args: Record<string, unknown>) => {
    calls.push([command, args]);
    if (command === "agent_list")
      return ["folio", "reviewer"].map((id) => ({
        id,
        name: id === "folio" ? "Folio" : "Reviewer",
        handle: id,
        handle_ambiguous: false,
        avatar: "",
        description: "",
        instructions: "",
        preferences: "",
        runs_with: { harness: "codex", model: null },
        advisers: [],
      }));
    if (command === "project_agents") return ["folio"];
    if (command === "chat_assign_to_start" || command === "change_ticket")
      return {
        ...ticket(assigned),
        title: "Film the reel",
        body: "",
        status: "Todo",
        trashed: false,
        tags: [],
        plan_id: null,
        availability: null,
        parent: null,
        children: [],
        prerequisites: [],
      };
    return command === "workspace_change_token"
      ? 1
      : bridgeDefault(command, args);
  },
}));

const start = vi.fn<NonNullable<ChatClient["startTicketAgent"]>>();
const requestChat = vi.fn();
let working: ReturnType<typeof ticketAgentSchema.parse>[] = [];

beforeEach(() => {
  calls.length = 0;
  working = [];
  start.mockReset().mockResolvedValue({ chat_id: "c1", send_error: null });
  requestChat.mockReset();
});
afterEach(cleanup);

function show(children: React.ReactNode) {
  const client = new Proxy(unavailableChatClient, {
    get: (target, key) =>
      key === "startTicketAgent"
        ? start
        : key === "ticketAgents"
          ? async () => working
          : Reflect.get(target, key),
  });
  return render(
    <TestReads>
      <ChatClientContext value={client}>
        <ChatFeatureContext
          value={{
            overview: {} as never,
            revision: 0,
            openRequest: null,
            chatRequest: null,
            requestChat,
          }}
        >
          <StatusLineRegion>{children}</StatusLineRegion>
        </ChatFeatureContext>
      </ChatClientContext>
    </TestReads>,
  );
}

const picker = (agent?: Ticket["assigned_agent"]) => (
  <AgentPicker
    ticket={ticket(agent)}
    refresh={async () => {}}
    open
    onOpenChange={() => {}}
    trigger={<button>Agent</button>}
  />
);

const runs = [
  ticketAgentSchema.parse({
    id: "c1",
    chat_id: "c1",
    chat_title: "Work on T-KQ1",
    harness_name: "Codex",
    title: "Work on T-KQ1",
    started_at: "2026-12-28T10:00:00Z",
    started_agent_id: "folio",
  }),
];

test("Ctrl ↵ on the picked Agent assigns it and then starts it", async () => {
  show(picker());
  const dialog = await screen.findByRole("dialog", { name: "Agent" });
  await within(dialog).findAllByRole("option");
  const both = within(dialog).getByRole("button", { name: "Assign and start" });
  expect(both).toHaveProperty("disabled", true);

  const search = within(dialog).getByRole("combobox");
  fireEvent.keyDown(search, { key: "Enter" });
  await act(async () => {
    fireEvent.keyDown(search, { key: "Enter", ctrlKey: true });
  });

  expect(calls.find(([name]) => name === "chat_assign_to_start")?.[1]).toEqual({
    reference: "T-KQ1",
    agentId: "folio",
    expected: null,
  });
  expect(start).toHaveBeenCalledExactlyOnceWith({
    reference: "T-KQ1",
    agent_id: "folio",
  });
  expect(await screen.findByText("Folio started on T-KQ1")).toBeTruthy();
});

test("a start that fails says why, and Start offers another try", async () => {
  start.mockRejectedValueOnce({
    code: "failed",
    message: "Codex was not found",
  });
  show(<AgentStart ticket={ticket()} agent={assigned} rail />);
  const button = screen.getByRole("button", { name: "Start Folio on T-KQ1" });

  await act(async () => {
    fireEvent.click(button);
    fireEvent.click(button);
  });
  expect(
    await screen.findByText("Nothing started. Codex was not found."),
  ).toBeTruthy();
  await act(async () => {
    fireEvent.click(button);
  });

  expect(start.mock.calls).toHaveLength(2);
});

test("while the Agent works, Working opens its Chat and the picker says it stays", async () => {
  working = runs;
  show(
    <>
      <AgentStart ticket={ticket()} agent={assigned} rail />
      {picker(assigned)}
    </>,
  );
  const open = await screen.findByRole("button", {
    name: "Open Folio’s Chat",
    hidden: true,
  });
  expect(open.textContent).toBe("Working");
  fireEvent.click(open);
  expect(requestChat).toHaveBeenCalledWith(
    expect.objectContaining({ kind: "open", chatId: "c1", from: "T-KQ1" }),
  );

  const dialog = screen.getByRole("dialog", { name: "Agent" });
  expect(within(dialog).queryByText(/keeps working/)).toBeNull();
  fireEvent.click(
    await within(dialog).findByRole("option", { name: /Reviewer/ }),
  );
  expect(
    within(dialog).getByText("Folio keeps working in its Chat."),
  ).toBeTruthy();
  await act(async () => {
    fireEvent.click(within(dialog).getByRole("option", { name: "No Agent" }));
  });
  expect(
    await screen.findByText(
      "T-KQ1 has no Agent now. Folio keeps working in its Chat.",
    ),
  ).toBeTruthy();
});

test("after a handoff the ticket's Agent is not the one the Chat was started for", async () => {
  working = [{ ...runs[0]!, agent_id: "reviewer", agent_name: "Reviewer" }];
  show(<AgentStart ticket={ticket()} agent={assigned} rail />);
  expect(
    await screen.findByRole("button", { name: "Start Folio on T-KQ1" }),
  ).toBeTruthy();
});
