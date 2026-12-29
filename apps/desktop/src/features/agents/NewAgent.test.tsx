// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { AgentsView } from "@/features/agents/AgentsView";
import { ChatClientContext } from "@/features/chats/client";
import { ChatProvider } from "@/features/chats/ChatProvider";
import {
  createMockChatClient,
  type MockChatClient,
} from "@/features/chats/mock-client";
import { TestReads } from "@/lib/workspace-reads/testing";
import { forgetKept } from "@/features/discussions/kept";
import { bridgeDefault } from "@/test/bridge-defaults";

const bridge = vi.hoisted(() => ({ calls: [] as [string, unknown][] }));

vi.mock("@tauri-apps/api/core", () => {
  return {
    invoke: async (command: string, args: never) => {
      bridge.calls.push([command, args]);
      if (command === "agent_list") return [];
      if (command === "agent_templates")
        return [
          {
            id: "reviewer",
            profile: {
              name: "Reviewer",
              avatar: "R",
              description: "Finds gaps",
              instructions: "Challenge ambiguity.",
            },
          },
        ];
      if (command === "agent_create")
        return {
          agent: {
            id: "new",
            handle: "reviewer",
            handle_ambiguous: false,
            avatar: "",
            description: "",
            instructions: "",
            preferences: "",
            advisers: [],
            runs_with: { harness: "claude-code", model: null },
            ...(args as { changes: object }).changes,
          },
          automations: [],
          unattended_kept: null,
        };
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

let client: MockChatClient;
beforeEach(() => {
  client = createMockChatClient({ chats: [] });
  bridge.calls = [];
});
afterEach(() => {
  cleanup();
  forgetKept();
  localStorage.clear();
});

const openNewAgent = async () => {
  render(
    <TestReads>
      <ChatClientContext value={client}>
        <ChatProvider>
          <AgentsView />
        </ChatProvider>
      </ChatClientContext>
    </TestReads>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "New Agent" }));
};
const review = () =>
  fireEvent.click(screen.getByRole("button", { name: "Review profile" }));
/** Writes the job on the start page. */
const describe = async (job: string) =>
  fireEvent.change(await screen.findByLabelText("What should your Agent do?"), {
    target: { value: job },
  });
/** Opens the drafting Chat with the job written, and sends it from there. */
const draftInChat = async () => {
  fireEvent.click(screen.getByRole("button", { name: "Draft in Chat" }));
  const send = await screen.findByRole("button", { name: "Start Chat" });
  await waitFor(() => expect(send.hasAttribute("disabled")).toBe(false));
  expect(client.created).toHaveLength(0);
  fireEvent.click(send);
};
const value = (label: string) =>
  (screen.getByLabelText(label) as HTMLInputElement).value;
const saves = () => bridge.calls.filter(([name]) => name === "agent_create");

test("a template fills the editable profile and saves only on Save", async () => {
  await openNewAgent();
  fireEvent.click(await screen.findByRole("radio", { name: "Template" }));
  await screen.findByRole("radio", { name: /Reviewer/ });
  review();

  expect(value("Name")).toBe("Reviewer");
  expect(value("Instructions")).toBe("Challenge ambiguity.");
  expect(saves()).toEqual([]);

  fireEvent.change(screen.getByLabelText("Instructions"), {
    target: { value: "Challenge retries." },
  });
  fireEvent.click(screen.getByRole("button", { name: "Save profile" }));

  await waitFor(() =>
    expect(saves()).toEqual([
      [
        "agent_create",
        {
          changes: {
            name: "Reviewer",
            avatar: "R",
            description: "Finds gaps",
            instructions: "Challenge retries.",
            runs_with: { harness: "claude-code", model: null },
          },
        },
      ],
    ]),
  );
});

test("describing the job drafts in a Chat, and the draft is reviewed before it is saved", async () => {
  await openNewAgent();
  await describe("Catch double charges");
  await draftInChat();

  await waitFor(() => expect(client.created).toHaveLength(1));
  expect(client.created[0]?.message).toContain("Catch double charges");
  expect(client.created[0]?.message).toContain("```ticketd-agent");
  expect(client.created[0]).not.toHaveProperty("home");
  expect(screen.queryByRole("button", { name: "Review draft" })).toBeNull();

  act(() =>
    client.push("chat-1", {
      id: "reply",
      at: new Date().toISOString(),
      kind: "response",
      state: "complete",
      text: '```ticketd-agent\n{"name":"Charge checker","instructions":"Check retries."}\n```',
    }),
  );
  fireEvent.click(await screen.findByRole("button", { name: "Review draft" }));

  expect(value("Name")).toBe("Charge checker");
  expect(value("Instructions")).toBe("Check retries.");
  expect(saves()).toEqual([]);
  fireEvent.click(screen.getByRole("button", { name: "Back" }));
  expect(screen.getByRole("button", { name: "Back to the Chat" })).toBeTruthy();
});

test("words changed in the drafting Chat are not replaced by the job", async () => {
  await openNewAgent();
  await describe("Catch double charges");
  fireEvent.click(screen.getByRole("button", { name: "Draft in Chat" }));
  fireEvent.change(await screen.findByDisplayValue("Catch double charges"), {
    target: { value: "Catch double refunds" },
  });

  fireEvent.click(screen.getByRole("button", { name: "Back to the profile" }));
  fireEvent.click(screen.getByRole("button", { name: "Draft in Chat" }));

  expect(await screen.findByDisplayValue("Catch double refunds")).toBeTruthy();
});

test("typed words and the drafting Chat stay until the Agent is created or discarded", async () => {
  await openNewAgent();
  await describe("Catch double charges");
  await draftInChat();
  await waitFor(() => expect(client.created).toHaveLength(1));

  fireEvent.click(screen.getByRole("button", { name: "Back to the profile" }));
  fireEvent.click(screen.getByRole("radio", { name: "Manual" }));
  review();
  fireEvent.change(screen.getByLabelText("Name"), {
    target: { value: "Ledger" },
  });
  fireEvent.change(screen.getByLabelText("Instructions"), {
    target: { value: "Check totals." },
  });

  // Leaving Agents altogether, then coming back.
  cleanup();
  await openNewAgent();
  expect(value("Name")).toBe("Ledger");
  expect(value("Instructions")).toBe("Check totals.");

  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  expect(screen.queryByLabelText("Name")).toBeNull();
  expect(screen.queryByRole("button", { name: "Discard" })).toBeNull();
});

test("saving a new planning Agent returns its profile to Today", async () => {
  const onPlanningAgent = vi.fn(async () => {});
  render(
    <TestReads>
      <ChatClientContext value={client}>
        <ChatProvider>
          <AgentsView
            route={{ page: "new", planning: true }}
            onPlanningAgent={onPlanningAgent}
          />
        </ChatProvider>
      </ChatClientContext>
    </TestReads>,
  );
  fireEvent.click(await screen.findByRole("radio", { name: "Template" }));
  await screen.findByRole("radio", { name: /Reviewer/ });
  review();
  fireEvent.click(screen.getByRole("button", { name: "Save profile" }));
  await waitFor(() =>
    expect(onPlanningAgent).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({
        id: "new",
        name: "Reviewer",
        runs_with: { harness: "claude-code", model: null },
      }),
    ),
  );
});
