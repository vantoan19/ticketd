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
import { afterEach, expect, test, vi } from "vitest";
import { ChatClientContext } from "@/features/chats/client";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { ChatsView } from "@/features/chats/ChatsView";
import {
  createMockChatClient,
  type MockChat,
} from "@/features/chats/mock-client";
import {
  antigravityChat,
  codexChat,
  DEMO,
  failedChat,
  subAgentFixtures,
} from "@/features/chats/sub-agent-fixtures";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const watching = new Map<Element, ResizeObserverCallback>();
window.ResizeObserver = class {
  constructor(private callback: ResizeObserverCallback) {}
  observe(element: Element) {
    watching.set(element, this.callback);
  }
  unobserve() {}
  disconnect() {}
};

afterEach(() => {
  cleanup();
  watching.clear();
});

async function open(chat: MockChat) {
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
    await screen.findByRole("button", {
      name: new RegExp(`^${chat.chat.title}`),
    }),
  );
  await screen.findByRole("heading", { name: chat.chat.title });
  return client;
}

const row = (name: RegExp | string) =>
  screen.getByRole("button", { name: name });

test("a sub-agent row keeps its bot icon when the run finishes", async () => {
  const fixtures = subAgentFixtures();
  const client = await open(fixtures.running);
  const running = row(/^Sub-agent Find limiter bypasses, working/);
  const bots = running.querySelectorAll(".lucide-bot");
  const spinners = running.querySelectorAll(".lucide-loader-circle");
  const clock = within(running).getByText(/^\d+m(?: \d+s)?$/);
  expect(bots).toHaveLength(1);
  expect(spinners).toHaveLength(1);
  expect(bots[0]?.compareDocumentPosition(clock)).toBe(
    Node.DOCUMENT_POSITION_FOLLOWING,
  );
  expect(spinners[0]?.compareDocumentPosition(clock)).toBe(
    Node.DOCUMENT_POSITION_PRECEDING,
  );

  const completed = fixtures.finished.items?.find(
    (item) => item.kind === "sub_agent" && item.sub_agent === DEMO.bypass.id,
  );
  if (!completed) throw new Error("Missing completed sub-agent row");
  act(() => client.push(fixtures.running.chat.id, completed));

  const finished = await screen.findByRole("button", {
    name: /^Sub-agent Find limiter bypasses, finished/,
  });
  expect(finished.querySelectorAll(".lucide-bot")).toHaveLength(1);
  expect(finished.querySelector(".lucide-loader-circle")).toBeNull();
});

test("a Chat shows one row per direct sub-agent, with its state, and none of its work", async () => {
  await open(subAgentFixtures().finished);
  expect(row("Sub-agent Find limiter bypasses, finished, 2m 40s")).toBeTruthy();
  expect(
    row("Sub-agent Check limiter test coverage, finished, 4m"),
  ).toBeTruthy();
  expect(row("Sub-agent Proofread the API docs, finished, 1m 4s")).toBeTruthy();
  // Rows stay under the folded turn, and the sub-agents' own steps are not in the Chat.
  expect(screen.queryByText(/x-api-key/)).toBeNull();
  expect(screen.queryByText(/The key lookup returns early/)).toBeNull();
});

test("running, failed, stopped, lost and resumed rows say so in their suffix", async () => {
  await open(subAgentFixtures().running);
  const running = row(/^Sub-agent Find limiter bypasses, working, 2m/);
  expect(running.getAttribute("data-running")).toBe("");
  expect(running.textContent).toMatch(/Find limiter bypasses · 2m \d+s/);
  cleanup();
  await open(subAgentFixtures().stopped);
  expect(row(/^Sub-agent Find limiter bypasses, stopped/).textContent).toBe(
    "Find limiter bypasses · Stopped",
  );
  cleanup();
  await open(subAgentFixtures().lost);
  expect(
    row(/^Sub-agent Find limiter bypasses, contact lost/).textContent,
  ).toBe("Find limiter bypasses · Contact lost");
  cleanup();
  await open(subAgentFixtures().resumed);
  expect(
    screen
      .getAllByRole("button", { name: /^Sub-agent Find limiter bypasses/ })
      .map((one) => one.textContent),
  ).toEqual([
    "Find limiter bypasses · Contact lost",
    expect.stringMatching(/^Find limiter bypasses · Resumed · \d+s$/),
  ]);
  cleanup();
  await open(failedChat());
  expect(row(/^Sub-agent Review the retry backoff, failed/).textContent).toBe(
    "Review the retry backoff · Failed",
  );
});

test("Antigravity's sub-agent shows its duration when it finishes", async () => {
  await open(antigravityChat());
  expect(
    row(/^Sub-agent Scan the session routes, finished, 2m/).textContent,
  ).toBe("Scan the session routes · 2m");
});

test("only direct sub-agents are rows in the Chat", async () => {
  await open(codexChat());
  expect(
    screen.getByRole("button", { name: /^Sub-agent Update the refund calls/ }),
  ).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: /Run the payment tests/ }),
  ).toBeNull();
});

test("Enter opens a sub-agent's view: the path back, the brief, its own work and no composer", async () => {
  await open(subAgentFixtures().finished);
  fireEvent.click(row(/^Sub-agent Find limiter bypasses/));
  const heading = await screen.findByRole("heading", {
    name: "Find limiter bypasses",
  });
  await waitFor(() => expect(document.activeElement).toBe(heading));
  expect(
    screen.getByRole("button", { name: "Back to Review the rate limiter" }),
  ).toBeTruthy();
  expect(
    screen.getByText("Asked by the main agent · Explore · Claude Haiku 5.5"),
  ).toBeTruthy();
  expect(
    screen.getByText(/^Find every way a request could get past/),
  ).toBeTruthy();
  // Its own work, and its result as the final response.
  expect(screen.getByText(/^Found one way around the limiter/)).toBeTruthy();
  expect(
    screen.getByRole("button", { name: /^Worked for 2m 40s/ }),
  ).toBeTruthy();
  // Not the main agent's, not a composer, no Chat actions.
  const pane = within(
    screen.getByRole("region", { name: "Find limiter bypasses" }),
  );
  expect(pane.queryByText(/I started three reviewers/)).toBeNull();
  expect(screen.queryByRole("textbox")).toBeNull();
  expect(screen.queryByRole("button", { name: "Chat actions" })).toBeNull();
  expect(screen.getByRole("button", { name: "Close Chat" })).toBeTruthy();
});

test("a brief that the pane later narrows past four lines offers Show more", async () => {
  await open(subAgentFixtures().finished);
  fireEvent.click(row(/^Sub-agent Find limiter bypasses/));
  await screen.findByRole("heading", { name: "Find limiter bypasses" });
  expect(screen.queryByRole("button", { name: "Show more" })).toBeNull();
  const box = document.querySelector<HTMLElement>(".chat-brief-text")!;
  Object.defineProperty(box, "clientHeight", { configurable: true, value: 80 });
  Object.defineProperty(box, "scrollHeight", {
    configurable: true,
    value: 100,
  });
  act(() => watching.get(box)?.([], {} as unknown as ResizeObserver));
  expect(screen.getByRole("button", { name: "Show more" })).toBeTruthy();
});

test("Back, Esc and Cmd+[ return to the Chat with the row focused, and Esc stops nothing", async () => {
  const client = await open(subAgentFixtures().running);
  const stop = vi.spyOn(client, "stop");
  for (const leave of [
    () =>
      fireEvent.click(
        screen.getByRole("button", { name: "Back to Review the rate limiter" }),
      ),
    () =>
      fireEvent.keyDown(document.activeElement ?? document.body, {
        key: "Escape",
      }),
    () =>
      fireEvent.keyDown(document.activeElement ?? document.body, {
        key: "[",
        metaKey: true,
      }),
  ]) {
    fireEvent.click(row(/^Sub-agent Check limiter test coverage/));
    await screen.findByRole("heading", { name: "Check limiter test coverage" });
    leave();
    await screen.findByRole("heading", { name: "Review the rate limiter" });
    await waitFor(() =>
      expect(document.activeElement).toBe(
        row(/^Sub-agent Check limiter test coverage/),
      ),
    );
  }
  expect(stop).not.toHaveBeenCalled();
});

test("how a sub-agent ended is said under its last words", async () => {
  const states = subAgentFixtures();
  await open(states.stopped);
  fireEvent.click(row(/^Sub-agent Find limiter bypasses/));
  await screen.findByRole("heading", { name: "Find limiter bypasses" });
  expect(screen.getByText("You stopped it.")).toBeTruthy();
  expect(screen.getByRole("button", { name: /^Stopped after/ })).toBeTruthy();
  cleanup();
  await open(states.stopped);
  fireEvent.click(row(/^Sub-agent Check limiter test coverage/));
  await screen.findByRole("heading", { name: "Check limiter test coverage" });
  expect(screen.getByText("The main agent stopped it.")).toBeTruthy();
  cleanup();
  await open(states.stoppedByTicketd);
  fireEvent.click(row(/^Sub-agent Find limiter bypasses/));
  await screen.findByRole("heading", { name: "Find limiter bypasses" });
  expect(screen.getByText("Stopped when Chat was turned off.")).toBeTruthy();
  cleanup();
  await open(states.stoppedByTicketd);
  fireEvent.click(row(/^Sub-agent Check limiter test coverage/));
  await screen.findByRole("heading", { name: "Check limiter test coverage" });
  expect(screen.getByText("ticketd stopped it.")).toBeTruthy();
  cleanup();
  await open(states.lost);
  fireEvent.click(row(/^Sub-agent Find limiter bypasses/));
  await screen.findByRole("heading", { name: "Find limiter bypasses" });
  expect(
    screen.getByText(
      "Contact lost when ticketd quit. Claude Code can resume it.",
    ),
  ).toBeTruthy();
  expect(
    screen.getByRole("button", { name: /^Contact lost after/ }),
  ).toBeTruthy();
  cleanup();
  await open(failedChat());
  fireEvent.click(row(/^Sub-agent Review the retry backoff/));
  await screen.findByRole("heading", { name: "Review the retry backoff" });
  expect(screen.getByRole("button", { name: /^Failed after/ })).toBeTruthy();
  expect(
    screen.getByText(
      /^This sub-agent failed\. Claude Code ended it with an error/,
    ),
  ).toBeTruthy();
});

test("a resumed sub-agent shows its runs, split by a quiet line", async () => {
  await open(subAgentFixtures().resumed);
  fireEvent.click(
    screen.getAllByRole("button", {
      name: /^Sub-agent Check limiter test coverage/,
    })[1]!,
  );
  await screen.findByRole("heading", { name: "Check limiter test coverage" });
  expect(
    screen.getByRole("separator", { name: "Resumed by the main agent" }),
  ).toBeTruthy();
  expect(
    screen.getByRole("button", { name: /^Contact lost after/ }),
  ).toBeTruthy();
  // No "Contact lost when ticketd quit" line while its second run goes on.
  expect(screen.queryByText(/Contact lost when ticketd quit/)).toBeNull();
});

test("a nested sub-agent opens from its parent's view with the whole path back, and Codex says what it does not report", async () => {
  await open(codexChat());
  fireEvent.click(row(/^Sub-agent Update the refund calls/));
  await screen.findByRole("heading", { name: "Update the refund calls" });
  fireEvent.click(row(/^Sub-agent Run the payment tests/));
  const heading = await screen.findByRole("heading", {
    name: "Run the payment tests",
  });
  expect(
    screen.getByRole("button", { name: "Back to Upgrade the payment client" }),
  ).toBeTruthy();
  expect(
    screen.getByRole("button", { name: "Back to Update the refund calls" }),
  ).toBeTruthy();
  expect(
    screen.getByText(
      "Asked by the sub-agent Update the refund calls · GPT-6.2",
    ),
  ).toBeTruthy();
  expect(
    screen.getByText("Codex doesn't report what a sub-agent was asked."),
  ).toBeTruthy();
  expect(heading).toBeTruthy();
  // One step back goes to the parent, with its row focused.
  fireEvent.click(
    screen.getByRole("button", { name: "Back to Update the refund calls" }),
  );
  await screen.findByRole("heading", { name: "Update the refund calls" });
  await waitFor(() =>
    expect(document.activeElement).toBe(
      row(/^Sub-agent Run the payment tests/),
    ),
  );
});

test("Antigravity's view shows its reply with no limits banner", async () => {
  await open(antigravityChat());
  fireEvent.click(row(/^Sub-agent Scan the session routes/));
  await screen.findByRole("heading", { name: "Scan the session routes" });
  expect(
    screen.queryByText(/doesn't report a sub-agent's messages/),
  ).toBeNull();
  expect(
    screen.getByText(/^Checked both sign-in and role-change handlers/),
  ).toBeTruthy();
  expect(screen.getByRole("button", { name: /^Worked for 2m/ })).toBeTruthy();
});

test("a harness declaring no sub-agent text or end shows its limits banner and turn-end copy", async () => {
  const base = antigravityChat();
  const limited: MockChat = {
    ...base,
    chat: {
      ...base.chat,
      sub_agents: base.chat.sub_agents.map((agent) => ({
        ...agent,
        capabilities: {
          ...agent.capabilities,
          text: false,
          reasoning: false,
          end: false,
        },
      })),
    },
  };
  await open(limited);
  expect(
    row(/^Sub-agent Scan the session routes, ended with the turn/).textContent,
  ).toBe("Scan the session routes · Ended with the turn");
  fireEvent.click(row(/^Sub-agent Scan the session routes/));
  await screen.findByRole("heading", { name: "Scan the session routes" });
  expect(
    screen.getByText(
      "Antigravity doesn't report a sub-agent's messages or when it finishes, and can't stop one alone. ticketd shows its steps and counts it as ended when the turn ends.",
    ),
  ).toBeTruthy();
  expect(
    screen.getByRole("button", { name: /^Ended with the turn after 2m/ }),
  ).toBeTruthy();
});

test("a sub-agent just started says it is starting, and a running one has only its control row", async () => {
  const states = subAgentFixtures();
  await open(states.running);
  fireEvent.click(row(/^Sub-agent Check limiter test coverage/));
  await screen.findByRole("heading", { name: "Check limiter test coverage" });
  // Only the control row (state and Stop, where the harness can stop it): no request, no composer.
  const tray = document.querySelector(".chat-tray") as HTMLElement;
  expect(
    within(tray).getByRole("button", { name: /^Stop Check/ }),
  ).toBeTruthy();
  expect(tray.querySelector("[data-request]")).toBeNull();
  expect(within(document.body).queryByRole("textbox")).toBeNull();
});
