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
import {
  ChatClientContext,
  type TranscriptItem,
} from "@/features/chats/client";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { ChatsView } from "@/features/chats/ChatsView";
import { useChatFeature } from "@/features/chats/use-chats";
import { useRef } from "react";
import { BesideTicket, TicketNavigation } from "@/features/tickets/navigation";
import { RightChatSidebar } from "@/features/chats/RightChatSidebar";
import { agentBranches } from "@/features/chats/sub-agents";
import { createOwnerTabsRegistry } from "@/features/tabs/owner-tabs";
import {
  createMockChatClient,
  type MockChat,
} from "@/features/chats/mock-client";
import {
  antigravityChat,
  codexChat,
  DEMO,
  failedChat,
  heroChat,
  subAgentFixtures,
} from "@/features/chats/sub-agent-fixtures";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const watching = new Map<Element, ResizeObserverCallback>();
const watchingAll = new Map<Element, ResizeObserverCallback[]>();
window.ResizeObserver = class {
  constructor(private callback: ResizeObserverCallback) {}
  observe(element: Element) {
    watching.set(element, this.callback);
    const list = watchingAll.get(element) ?? [];
    list.push(this.callback);
    watchingAll.set(element, list);
  }
  unobserve() {}
  disconnect() {}
};

afterEach(() => {
  cleanup();
  watching.clear();
  watchingAll.clear();
});

async function open(
  chat: MockChat,
  onOpenTicket: ((reference: string) => void) | null = null,
  client = createMockChatClient({ chats: [chat] }),
) {
  render(
    <TicketNavigation.Provider value={onOpenTicket}>
      <ChatClientContext value={client}>
        <ChatProvider>
          <TestReads>
            <ChatsView
              {...(onOpenTicket && {
                beside: null,
                onBeside: (reference: string | null, how: "open" | "close") => {
                  if (how === "open" && reference) onOpenTicket(reference);
                },
              })}
            />
          </TestReads>
        </ChatProvider>
      </ChatClientContext>
    </TicketNavigation.Provider>,
  );
  fireEvent.click(
    await screen.findByRole("button", {
      name: new RegExp(`^${chat.chat.title}`),
    }),
  );
  await screen.findByRole("heading", { name: chat.chat.title });
  return client;
}

test("a completed Turn shows its sub-agents' latest screenshots below the answer", async () => {
  const finished = subAgentFixtures().finished;
  const agents = [DEMO.bypass, DEMO.bypass, DEMO.tests, DEMO.docs];
  const ids = agents.map(
    (_, index) => `00000000-0000-4000-8000-00000000000${index}`,
  );
  const pictures = agents.map((agent, index): TranscriptItem => ({
    kind: "steps",
    id: `result-capture-${index}`,
    at: `2027-01-01T10:00:0${index}Z`,
    owner: agent.id,
    turn_id: `${agent.id}:run-1`,
    steps: [
      {
        kind: "other",
        target: `Review screenshot ${index + 1}`,
        state: "done",
        pictures: [
          { id: ids[index]!, kind: "screenshot", width: 320, height: 180 },
        ],
      },
    ],
  }));
  const chat = { ...finished, items: [...(finished.items ?? []), ...pictures] };
  const client = createMockChatClient({ chats: [chat] });
  vi.spyOn(client, "listStepPictures").mockResolvedValue(ids);
  vi.spyOn(client, "readStepPicture").mockResolvedValue(
    Uint8Array.of(137, 80, 78, 71, 13, 10, 26, 10),
  );
  await open(chat, null, client);

  const detail = within(screen.getByTestId("chat-detail"));
  const answer = detail.getByText(/I started three reviewers/);
  const strip = await detail.findByRole("group", {
    name: "Sub-agent screenshots",
  });
  expect(
    answer.compareDocumentPosition(strip) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: /^Sub-agent Find limiter bypasses/ }),
  ).toBeNull();
  await waitFor(() =>
    expect(within(strip).getAllByRole("button")).toHaveLength(3),
  );
  expect(
    detail.getByRole("button", { name: "All 4 screenshots" }),
  ).toBeTruthy();
  fireEvent.click(
    within(strip).getByRole("button", {
      name: `Open screenshot from ${DEMO.bypass.title}`,
    }),
  );
  const gallery = await screen.findByRole("region", { name: "Screenshots" });
  expect(within(gallery).getByText("Review screenshot 2")).toBeTruthy();
  fireEvent.click(
    within(gallery).getByRole("button", { name: "Next", exact: true }),
  );
  expect(within(gallery).getByText("Review screenshot 3")).toBeTruthy();
  fireEvent.click(
    within(gallery).getByRole("button", { name: "Show in Chat" }),
  );
  await screen.findByRole("heading", { name: DEMO.tests.title });
  expect(document.activeElement?.getAttribute("data-chat-search")).toBe(
    "result-capture-2:0",
  );
});

test("each Sub-agent keeps its newest available screenshot from work through completion", async () => {
  const active = [{ status: "running" as const, startedAgo: 1000, work: [] }];
  const running = heroChat(
    { bypass: active, tests: active, docs: active },
    { replied: false },
  );
  const captures = [
    [DEMO.bypass, "Before correction"],
    [DEMO.bypass, "After correction"],
    [DEMO.tests, "Test output"],
    [DEMO.docs, "Docs preview"],
  ] as const;
  const ids = captures.map(
    (_, index) => `00000000-0000-4000-8000-00000000000${index}`,
  );
  const pictures = captures.map(
    ([agent, target], index) =>
      ({
        kind: "steps",
        id: `capture-${index}`,
        at: `2027-01-01T10:00:0${index}Z`,
        owner: agent.id,
        turn_id: `${agent.id}:run-1`,
        steps: [
          {
            kind: "other",
            target,
            state: "done",
            pictures: [
              {
                id: ids[index]!,
                kind: "screenshot",
                width: 320,
                height: 180,
              },
            ],
          },
        ],
      }) satisfies TranscriptItem,
  );
  const chat = {
    ...running,
    chat: { ...running.chat, id: "c-subagent-screenshots" },
    items: [...(running.items ?? []), ...pictures.slice(0, -1)],
  };
  const client = createMockChatClient({ chats: [chat] });
  const available = new Set(ids.slice(0, -1));
  vi.spyOn(client, "listStepPictures").mockImplementation(async () => [
    ...available,
  ]);
  vi.spyOn(client, "readStepPicture").mockResolvedValue(
    Uint8Array.of(137, 80, 78, 71, 13, 10, 26, 10),
  );
  await open(chat, null, client);

  const screenshot = (agent: (typeof captures)[number][0]) => ({
    name: `Open screenshot from ${agent.title}`,
  });
  const strip = await screen.findByRole("group", {
    name: "Sub-agent screenshots",
  });
  const first = await within(strip).findByRole(
    "button",
    screenshot(DEMO.bypass),
  );
  expect(
    within(strip).getByRole("button", screenshot(DEMO.tests)),
  ).toBeTruthy();
  expect(within(strip).queryByRole("button", screenshot(DEMO.docs))).toBeNull();
  expect(first.textContent).toBe(DEMO.bypass.title);
  const lastAgentRow = screen.getByRole("button", {
    name: /^Sub-agent Proofread the API docs/,
  });
  expect(
    lastAgentRow.compareDocumentPosition(strip) &
      Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  available.add(ids[3]!);
  act(() => client.push(chat.chat.id, pictures[3]!));
  await screen.findByRole("button", screenshot(DEMO.docs), {
    timeout: 4000,
  });
  fireEvent.click(first);
  const gallery = await screen.findByRole("region", { name: "Screenshots" });
  expect(within(gallery).getByText("After correction")).toBeTruthy();

  const { finished } = subAgentFixtures();
  act(() => {
    for (const item of finished.items ?? [])
      if (item.kind === "sub_agent") client.push(chat.chat.id, item);
  });
  await screen.findByRole("button", {
    name: /^Sub-agent Find limiter bypasses, finished/,
  });
  available.delete(ids[1]!);
  await waitFor(() => expect(first.isConnected).toBe(false), { timeout: 4000 });
  fireEvent.click(await screen.findByRole("button", screenshot(DEMO.bypass)));
  expect(await within(gallery).findByText("Before correction")).toBeTruthy();
  expect(screen.getByRole("button", screenshot(DEMO.tests))).toBeTruthy();
  expect(screen.getByRole("button", screenshot(DEMO.docs))).toBeTruthy();

  available.delete(ids[0]!);
  await waitFor(
    () =>
      expect(screen.queryByRole("button", screenshot(DEMO.bypass))).toBeNull(),
    { timeout: 4000 },
  );
  fireEvent.click(
    within(gallery).getByRole("button", { name: "Show in Chat" }),
  );
  const stepPictures = await screen.findAllByRole("group", {
    name: "Step pictures",
  });
  expect(
    await within(stepPictures[0]!).findByText("Preview expired"),
  ).toBeTruthy();
});

const row = (name: RegExp | string) =>
  screen.getByRole("button", { name: name });

function findFoldedTurn(details: RegExp) {
  // The descriptive label names the work. Elapsed time and counts are announced
  // as its description until the person expands it.
  return screen
    .getAllByRole("button")
    .find(
      (button) =>
        button.getAttribute("aria-expanded") === "false" &&
        details.test(
          button.getAttribute("aria-description") ?? button.textContent ?? "",
        ),
    );
}

const expandFoldedTurn = () => {
  const fold = findFoldedTurn(
    /Worked for|Stopped after|Failed after|Contact lost after/,
  );
  if (fold) fireEvent.click(fold);
};

async function openSubAgentDetails() {
  const layout = document.querySelector(".chat-layout") as HTMLElement;
  Object.defineProperty(layout, "clientWidth", {
    configurable: true,
    value: 1400,
  });
  Object.defineProperty(layout, "getBoundingClientRect", {
    configurable: true,
    value: () =>
      ({
        width: 1400,
        height: 900,
        top: 0,
        left: 0,
        right: 1400,
        bottom: 900,
        x: 0,
        y: 0,
        toJSON() {},
      }) as DOMRect,
  });
  act(() => {
    for (const cb of watchingAll.get(layout) ?? []) {
      cb(
        [
          {
            target: layout,
            contentRect: { width: 1400, height: 900 },
          } as unknown as ResizeObserverEntry,
        ],
        {} as ResizeObserver,
      );
    }
  });
  const toggle = await screen.findByRole("button", { name: /^Details/ });
  if (toggle.getAttribute("aria-pressed") !== "true") {
    fireEvent.click(toggle);
  }
  return screen.findByRole("complementary", { name: "Chat details" });
}

test("a sub-agent row keeps its bot icon when the run finishes", async () => {
  const fixtures = subAgentFixtures();
  const client = await open(fixtures.running);
  const running = row(/^Sub-agent Find limiter bypasses, working/);
  const runningContainer = running.closest(".chat-subagent-row") as HTMLElement;
  const bots = runningContainer.querySelectorAll(".lucide-bot");
  const spinners = runningContainer.querySelectorAll(".lucide-loader-circle");
  const clock = within(runningContainer).getByText(/^\d+m(?: \d+s)?$/);
  expect(bots).toHaveLength(1);
  expect(spinners).toHaveLength(1);
  expect(bots[0]?.compareDocumentPosition(clock)).toBe(
    Node.DOCUMENT_POSITION_FOLLOWING,
  );
  // Right side order: time, state, ›.
  expect(clock.compareDocumentPosition(spinners[0]!)).toBe(
    Node.DOCUMENT_POSITION_FOLLOWING,
  );

  const completed = fixtures.finished.items?.find(
    (item) => item.kind === "sub_agent" && item.sub_agent === DEMO.bypass.id,
  );
  if (!completed) throw new Error("Missing completed sub-agent row");
  act(() => client.push(fixtures.running.chat.id, completed));

  const finished = await screen.findByRole("button", {
    name: /^Sub-agent Find limiter bypasses, finished/,
  });
  const finishedContainer = finished.closest(
    ".chat-subagent-row",
  ) as HTMLElement;
  expect(finishedContainer.querySelectorAll(".lucide-bot")).toHaveLength(1);
  expect(finishedContainer.querySelector(".lucide-loader-circle")).toBeNull();
});

test("a Chat shows one row per direct sub-agent, with its state, and none of its work", async () => {
  await open(subAgentFixtures().finished);
  // Finished sub-agents start folded inside the finished turn summary line (T-UB956).
  expect(
    screen.queryByRole("button", {
      name: "Sub-agent Find limiter bypasses, finished, 2m 40s",
    }),
  ).toBeNull();
  const fold = findFoldedTurn(/Claude Code · Worked for .* · 3 sub-agents/);
  expect(fold?.getAttribute("aria-expanded")).toBe("false");
  fireEvent.click(fold!);
  expect(row("Sub-agent Find limiter bypasses, finished, 2m 40s")).toBeTruthy();
  expect(
    row("Sub-agent Check limiter test coverage, finished, 4m"),
  ).toBeTruthy();
  expect(row("Sub-agent Proofread the API docs, finished, 1m 4s")).toBeTruthy();
  // The sub-agents' own steps are not in the Chat.
  expect(screen.queryByText(/x-api-key/)).toBeNull();
  expect(screen.queryByText(/The key lookup returns early/)).toBeNull();
});

test("running, failed, stopped, lost and resumed rows say so in their suffix", async () => {
  const rowText = (name: RegExp) =>
    row(name).closest(".chat-subagent-row")?.textContent ?? "";
  await open(subAgentFixtures().running);
  const running = row(/^Sub-agent Find limiter bypasses, working, 2m/);
  expect(running.getAttribute("data-running")).toBe("");
  expect(rowText(/^Sub-agent Find limiter bypasses, working, 2m/)).toMatch(
    /Find limiter bypasses.*2m \d+s/,
  );
  cleanup();
  await open(subAgentFixtures().stopped);
  expandFoldedTurn();
  expect(rowText(/^Sub-agent Find limiter bypasses, stopped/)).toMatch(
    /Find limiter bypasses.* · Stopped/,
  );
  cleanup();
  await open(subAgentFixtures().lost);
  expandFoldedTurn();
  expect(rowText(/^Sub-agent Find limiter bypasses, contact lost/)).toMatch(
    /Find limiter bypasses.* · Contact lost/,
  );
  cleanup();
  await open(subAgentFixtures().resumed);
  expandFoldedTurn();
  expect(
    screen
      .getAllByRole("button", { name: /^Sub-agent Find limiter bypasses/ })
      .map((one) => one.closest(".chat-subagent-row")?.textContent),
  ).toEqual([
    expect.stringMatching(/^Find limiter bypasses.* · Contact lost$/),
    expect.stringMatching(/^Find limiter bypasses.*Starting…\d+s · Resumed$/),
  ]);
  cleanup();
  await open(failedChat());
  expandFoldedTurn();
  expect(rowText(/^Sub-agent Review the retry backoff, failed/)).toMatch(
    /Review the retry backoff/,
  );
  const failedRow = row(/^Sub-agent Review the retry backoff, failed/).closest(
    ".chat-subagent-row",
  );
  expect(failedRow?.querySelector(".chat-subagent-state-error")).toBeTruthy();
});

test("Antigravity's sub-agent shows its duration when it finishes", async () => {
  await open(antigravityChat());
  expandFoldedTurn();
  expect(
    row(/^Sub-agent Scan the session routes, finished, 2m/).closest(
      ".chat-subagent-row",
    )?.textContent,
  ).toMatch(/Scan the session routes.*2m/);
});

test("only direct sub-agents are rows in Main Chat and their count includes every descendant", async () => {
  const fixture = codexChat();
  const nested = fixture.chat.sub_agents.find(
    (agent) => agent.id === "sa-pay-tests",
  )!;
  await open({
    ...fixture,
    chat: {
      ...fixture.chat,
      sub_agents: [
        ...fixture.chat.sub_agents,
        {
          ...nested,
          id: "sa-fixtures",
          parent: nested.id,
          title: "Check refund fixtures",
        },
      ],
    },
  });
  const refunds = row(/^Sub-agent Update the refund calls/);
  expect(within(refunds).getByText("2 nested")).toBeTruthy();
  expect(
    within(
      screen.getByRole("region", { name: "Upgrade the payment client" }),
    ).queryByRole("button", { name: /Run the payment tests/ }),
  ).toBeNull();
});

test("Enter opens a sub-agent's page: Chat path back, Sub-agent pill, bordered brief, folded steps with Result card, no harness label or message actions, and status foot", async () => {
  await open(subAgentFixtures().finished);
  expandFoldedTurn();
  fireEvent.click(row(/^Sub-agent Find limiter bypasses/));
  const heading = await screen.findByRole("heading", {
    name: "Find limiter bypasses",
  });
  await waitFor(() => expect(document.activeElement).toBe(heading));
  expect(
    screen.getByRole("button", { name: "Back to Review the rate limiter" }),
  ).toBeTruthy();
  const pane = within(
    screen.getByRole("region", { name: "Find limiter bypasses" }),
  );
  expect(pane.getByText("Sub-agent")).toBeTruthy();
  const brief = document.querySelector(".chat-subagent-brief") as HTMLElement;
  expect(brief).toBeTruthy();
  expect(within(brief).getByText("Asked by the main agent")).toBeTruthy();
  expect(brief.querySelector(".harness-mark")).toBeTruthy();
  expect(
    within(brief).getByText(/^Find every way a request could get past/),
  ).toBeTruthy();
  // Telemetry bar and header ticket chips are retired.
  expect(pane.queryByRole("list", { name: "Sub-agent details" })).toBeNull();
  expect(pane.queryByRole("group", { name: "Linked tickets" })).toBeNull();
  // Steps fold into an inline disclosure; Result card follows with Copy.
  const fold = pane.getByRole("button", { name: /^\d+ steps?/ });
  expect(fold.getAttribute("aria-expanded")).toBe("false");
  const resultCard = pane.getByRole("region", {
    name: "Result, sent to the main agent",
  });
  expect(
    within(resultCard).getByText(/^Found one way around the limiter/),
  ).toBeTruthy();
  expect(
    within(resultCard).getByRole("button", { name: "Copy result" }),
  ).toBeTruthy();
  // No harness name label and no message action buttons.
  expect(pane.queryByText("Claude Code")).toBeNull();
  expect(pane.queryByRole("button", { name: "Copy response" })).toBeNull();
  expect(pane.queryByRole("button", { name: "Save as Document" })).toBeNull();
  expect(pane.queryByRole("button", { name: "Quote" })).toBeNull();
  // Unfolding steps reveals the sub-agent's own work without duplicating the Result card.
  fireEvent.click(fold);
  expect(fold.getAttribute("aria-expanded")).toBe("true");
  expect(
    pane.getByText(/The key lookup returns early when the header is missing/),
  ).toBeTruthy();
  expect(pane.queryByText("Claude Code")).toBeNull();
  expect(pane.getAllByText(/^Found one way around the limiter/)).toHaveLength(
    1,
  );
  // Foot bar shows final duration and guidance.
  const footer = within(
    pane.getByRole("region", { name: "Sub-agent status and actions" }),
  );
  expect(footer.getByText(/Finished in 2m 40s\./)).toBeTruthy();
  expect(footer.getByText("To ask more, message the main agent.")).toBeTruthy();
  // Not the main agent's, not a composer, no Chat actions.
  expect(pane.queryByText(/I started three reviewers/)).toBeNull();
  expect(pane.queryByRole("textbox")).toBeNull();
  const paneActions = pane.getByRole("button", { name: "Chat actions" });
  fireEvent.keyDown(paneActions, { key: "Enter" });
  expect(screen.getByRole("menuitem", { name: "Close Chat" })).toBeTruthy();
  expect(screen.queryByRole("menuitem", { name: /Archive/i })).toBeNull();
  fireEvent.keyDown(document.activeElement ?? document.body, { key: "Escape" });
});

test("a brief that the pane later narrows past four lines offers Show more", async () => {
  await open(subAgentFixtures().finished);
  expandFoldedTurn();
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
  expandFoldedTurn();
  fireEvent.click(row(/^Sub-agent Find limiter bypasses/));
  await screen.findByRole("heading", { name: "Find limiter bypasses" });
  expect(screen.getByText("You stopped it.")).toBeTruthy();
  expect(screen.getByRole("button", { name: /^Stopped after/ })).toBeTruthy();
  cleanup();
  await open(states.stopped);
  expandFoldedTurn();
  fireEvent.click(row(/^Sub-agent Check limiter test coverage/));
  await screen.findByRole("heading", { name: "Check limiter test coverage" });
  expect(screen.getByText("The main agent stopped it.")).toBeTruthy();
  cleanup();
  await open(states.stoppedByTicketd);
  expandFoldedTurn();
  fireEvent.click(row(/^Sub-agent Find limiter bypasses/));
  await screen.findByRole("heading", { name: "Find limiter bypasses" });
  expect(screen.getByText("Stopped when Chat was turned off.")).toBeTruthy();
  cleanup();
  await open(states.stoppedByTicketd);
  expandFoldedTurn();
  fireEvent.click(row(/^Sub-agent Check limiter test coverage/));
  await screen.findByRole("heading", { name: "Check limiter test coverage" });
  expect(screen.getByText("ticketd stopped it.")).toBeTruthy();
  cleanup();
  await open(states.lost);
  expandFoldedTurn();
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
  expandFoldedTurn();
  fireEvent.click(row(/^Sub-agent Review the retry backoff/));
  await screen.findByRole("heading", { name: "Review the retry backoff" });
  expect(screen.getByRole("button", { name: /^\d+ steps?/ })).toBeTruthy();
  const failedCard = screen.getByRole("status", { name: "Failed" });
  expect(failedCard.getAttribute("data-tone")).toBe("error");
  expect(
    within(failedCard).getByText(
      "Claude Code ended it with an error: the model's response hit its output limit.",
    ),
  ).toBeTruthy();
  const failedFooter = within(
    screen.getByRole("region", { name: "Sub-agent status and actions" }),
  );
  expect(failedFooter.getByText(/Failed after/)).toBeTruthy();
  expect(
    failedFooter.getByText("To try again, message the main agent."),
  ).toBeTruthy();
  cleanup();
  const bareFailure = failedChat();
  await open({
    ...bareFailure,
    chat: {
      ...bareFailure.chat,
      sub_agents: bareFailure.chat.sub_agents.map((agent) => ({
        ...agent,
        detail: null,
      })),
    },
    items: (bareFailure.items ?? []).filter(
      (item) => !(item.owner === "sa-retry" && item.kind === "marker"),
    ),
  });
  fireEvent.click(row(/^Sub-agent Review the retry backoff/));
  await screen.findByRole("heading", { name: "Review the retry backoff" });
  const bareCard = screen.getByRole("status", { name: "Failed" });
  expect(within(bareCard).getAllByText("Failed")).toHaveLength(1);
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
  const brief = document.querySelector(".chat-subagent-brief") as HTMLElement;
  expect(
    within(brief).getByText("Asked by Update the refund calls"),
  ).toBeTruthy();
  expect(brief.querySelector(".lucide-bot")).toBeTruthy();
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

test("Antigravity's view shows its reply in the Result card with no limits banner or harness label", async () => {
  await open(antigravityChat());
  expandFoldedTurn();
  fireEvent.click(row(/^Sub-agent Scan the session routes/));
  await screen.findByRole("heading", { name: "Scan the session routes" });
  expect(
    screen.queryByText(/doesn't report a sub-agent's messages/),
  ).toBeNull();
  const resultCard = screen.getByRole("region", {
    name: "Result, sent to the main agent",
  });
  expect(
    within(resultCard).getByText(
      /^Checked both sign-in and role-change handlers/,
    ),
  ).toBeTruthy();
  expect(screen.queryByText("Antigravity")).toBeNull();
  expect(screen.queryByRole("button", { name: "Copy response" })).toBeNull();
  expect(screen.getByRole("button", { name: /^\d+ steps?/ })).toBeTruthy();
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
  expandFoldedTurn();
  expect(
    row(/^Sub-agent Scan the session routes, ended with the turn/).closest(
      ".chat-subagent-row",
    )?.textContent,
  ).toMatch(/Scan the session routes.* · Ended with the turn/);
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
  const footer = within(
    screen.getByRole("region", { name: "Sub-agent status and actions" }),
  );
  expect(footer.getByRole("status").textContent).toBe("Ended with the turn");
  expect(footer.queryByRole("textbox")).toBeNull();
  expect(footer.queryByRole("button", { name: /^Stop/ })).toBeNull();
  expect(screen.queryByRole("list", { name: "Sub-agent details" })).toBeNull();
});

test("a running read-only sub-agent shows Working guidance foot with Stop and no harness label or actions", async () => {
  const states = subAgentFixtures();
  await open(states.running);
  fireEvent.click(row(/^Sub-agent Check limiter test coverage/));
  await screen.findByRole("heading", { name: "Check limiter test coverage" });
  const pane = within(
    screen.getByRole("region", { name: "Check limiter test coverage" }),
  );
  expect(pane.queryByText("Claude Code")).toBeNull();
  expect(pane.queryByRole("button", { name: "Copy response" })).toBeNull();
  // Only the control row (state, guidance, and Stop, where the harness can stop it): no request, no composer.
  const tray = document.querySelector(".chat-tray") as HTMLElement;
  expect(within(tray).getByText(/Working for \d+/)).toBeTruthy();
  expect(
    within(tray).getByText("To change its work, message the main agent."),
  ).toBeTruthy();
  expect(
    within(tray).getByRole("button", { name: /^Stop Check/ }),
  ).toBeTruthy();
  expect(tray.querySelector("[data-request]")).toBeNull();
  expect(within(document.body).queryByRole("textbox")).toBeNull();
});

test("a sub-agent row renders up to 2 sibling Ticket anchors and a +N overflow popover without nested buttons", async () => {
  const base = subAgentFixtures().finished;
  const linked = [
    {
      id: "t-1",
      reference: "T-UB471",
      title: "Add OAuth PKCE callback",
      status: "In progress",
      trashed: false,
    },
    {
      id: "t-2",
      reference: "T-UB472",
      title: "Persist named credentials",
      status: "Todo",
      trashed: true,
    },
    {
      id: "t-3",
      reference: "T-UB473",
      title: "Show account switcher",
      status: "In review",
      trashed: false,
    },
    {
      id: "t-4",
      reference: "T-UB474",
      title: "Verify account recovery",
      status: "Done",
      trashed: false,
    },
  ];
  const chat: MockChat = {
    ...base,
    chat: {
      ...base.chat,
      sub_agents: base.chat.sub_agents.map((agent, index) =>
        index === 0 ? { ...agent, linked_tickets: linked } : agent,
      ),
    },
  };
  const opened: string[] = [];
  await open(chat, (reference) => opened.push(reference));
  expandFoldedTurn();

  const rowButton = row(/^Sub-agent Find limiter bypasses/);
  const rowContainer = rowButton.closest(".chat-subagent-row") as HTMLElement;
  expect(rowContainer).toBeTruthy();
  // Zero nested <button> elements inside the row button.
  expect(rowButton.querySelector("button")).toBeNull();

  // First 2 inline Ticket anchors + +2 overflow trigger.
  const firstRef = within(rowContainer).getByRole("button", {
    name: "Open T-UB471 Add OAuth PKCE callback, In progress",
  });
  const trashedRef = within(rowContainer).getByRole("button", {
    name: "Open T-UB472 Persist named credentials, Todo (in Trash)",
  });
  expect(trashedRef.hasAttribute("data-trashed")).toBe(true);
  const more = within(rowContainer).getByRole("button", {
    name: "Show 2 more linked tickets",
  });
  expect(more.textContent).toBe("+2");
  expect(
    within(rowContainer).queryByRole("button", { name: /T-UB473/ }),
  ).toBeNull();

  // Clicking a sibling Ticket anchor opens the Ticket without opening SubAgentView.
  fireEvent.click(firstRef);
  expect(opened).toEqual(["T-UB471"]);
  expect(
    screen.queryByRole("heading", { name: "Find limiter bypasses" }),
  ).toBeNull();

  // Clicking +2 opens the popover with the remaining Ticket anchors, and clicking one opens it and closes the popover.
  fireEvent.click(more);
  const popover = await screen.findByRole("dialog", {
    name: "More linked tickets",
  });
  expect(within(popover).queryByText("T-UB471")).toBeNull();
  const thirdRef = within(popover).getByRole("button", {
    name: "Open T-UB473 Show account switcher, In review",
  });
  expect(within(popover).getByText("Show account switcher")).toBeTruthy();
  fireEvent.click(thirdRef);
  expect(opened).toEqual(["T-UB471", "T-UB473"]);
  await waitFor(() =>
    expect(
      screen.queryByRole("dialog", { name: "More linked tickets" }),
    ).toBeNull(),
  );

  // Clicking the primary row button opens SubAgentView.
  fireEvent.click(rowButton);
  expect(
    await screen.findByRole("heading", { name: "Find limiter bypasses" }),
  ).toBeTruthy();
});

test("Details Tickets displays sub-agent linked Tickets with × unlink and inline Undo while header chips stay removed", async () => {
  const base = subAgentFixtures().finished;
  const linked = [
    {
      id: "t-1",
      reference: "T-UB471",
      title: "Add OAuth PKCE callback",
      status: "In progress",
      trashed: false,
    },
    {
      id: "t-2",
      reference: "T-UB472",
      title: "Old trashed ticket",
      status: "Todo",
      trashed: true,
    },
  ];
  const chat: MockChat = {
    ...base,
    chat: {
      ...base.chat,
      sub_agents: base.chat.sub_agents.map((agent, index) =>
        index === 0 ? { ...agent, linked_tickets: linked } : agent,
      ),
    },
  };
  const opened: string[] = [];
  const client = await open(chat, (reference) => opened.push(reference));
  const setLinkSpy = vi.spyOn(client, "setSubAgentTicketLink");

  // Agent with 0 linked tickets omits header chips and Details Tickets section.
  expandFoldedTurn();
  fireEvent.click(row(/^Sub-agent Check limiter test coverage/));
  await screen.findByRole("heading", { name: "Check limiter test coverage" });
  expect(screen.queryByRole("group", { name: "Linked tickets" })).toBeNull();
  const details = await openSubAgentDetails();
  expect(within(details).queryByRole("region", { name: "Tickets" })).toBeNull();
  fireEvent.click(
    screen.getByRole("button", { name: "Back to Review the rate limiter" }),
  );
  await screen.findByRole("heading", { name: "Review the rate limiter" });

  // Agent with linked tickets omits header chips and shows them in Details Tickets.
  expandFoldedTurn();
  fireEvent.click(row(/^Sub-agent Find limiter bypasses/));
  await screen.findByRole("heading", { name: "Find limiter bypasses" });
  expect(screen.queryByRole("group", { name: "Linked tickets" })).toBeNull();

  const group = within(details).getByRole("region", { name: "Tickets" });
  const ticketLink = within(group).getByRole("button", {
    name: "Open T-UB471 Add OAuth PKCE callback",
  });
  expect(ticketLink.querySelector("button")).toBeNull();
  expect(within(ticketLink).getByText(/T-UB471/)).toBeTruthy();
  expect(within(ticketLink).getByText("Add OAuth PKCE callback")).toBeTruthy();

  const trashedLink = within(group).getByRole("button", {
    name: "Open T-UB472 Old trashed ticket (in Trash)",
  });
  expect(trashedLink.hasAttribute("data-trashed")).toBe(true);
  expect(within(trashedLink).getByText("(in Trash)")).toBeTruthy();

  fireEvent.click(ticketLink);
  expect(opened).toEqual(["T-UB471"]);

  // Click × to unlink T-UB471 and show inline Undo.
  const removeButton = within(group).getByRole("button", {
    name: "Remove the link to T-UB471 Add OAuth PKCE callback",
  });
  fireEvent.click(removeButton);

  expect(setLinkSpy).toHaveBeenCalledWith(
    chat.chat.id,
    "toolu_01bypass",
    "t-1",
    false,
  );
  await waitFor(() =>
    expect(
      within(group).queryByRole("button", {
        name: "Open T-UB471 Add OAuth PKCE callback",
      }),
    ).toBeNull(),
  );
  const undoButton = await screen.findByRole("button", {
    name: "Undo removing link to T-UB471",
  });
  expect(document.activeElement).toBe(undoButton);

  // Clicking Undo re-links T-UB471 and restores the chip.
  fireEvent.click(undoButton);
  expect(setLinkSpy).toHaveBeenCalledWith(
    chat.chat.id,
    "toolu_01bypass",
    "t-1",
    true,
  );
  expect(
    await within(group).findByRole("button", {
      name: "Open T-UB471 Add OAuth PKCE callback",
    }),
  ).toBeTruthy();
});

test("Details Tickets immediately displays an unlinked Ticket again if re-added via updated tickets while mounted", async () => {
  const base = subAgentFixtures().finished;
  const linked = [
    {
      id: "t-1",
      reference: "T-UB471",
      title: "Add OAuth PKCE callback",
      status: "In progress",
      trashed: false,
    },
    {
      id: "t-2",
      reference: "T-UB472",
      title: "Old trashed ticket",
      status: "Todo",
      trashed: true,
    },
  ];
  const chat: MockChat = {
    ...base,
    chat: {
      ...base.chat,
      sub_agents: base.chat.sub_agents.map((agent, index) =>
        index === 0 ? { ...agent, linked_tickets: linked } : agent,
      ),
    },
  };
  const client = await open(chat);

  expandFoldedTurn();
  fireEvent.click(row(/^Sub-agent Find limiter bypasses/));
  await screen.findByRole("heading", { name: "Find limiter bypasses" });
  const details = await openSubAgentDetails();

  const group = within(details).getByRole("region", { name: "Tickets" });
  fireEvent.click(
    within(group).getByRole("button", {
      name: "Remove the link to T-UB471 Add OAuth PKCE callback",
    }),
  );
  await waitFor(() =>
    expect(
      within(group).queryByRole("button", {
        name: "Open T-UB471 Add OAuth PKCE callback",
      }),
    ).toBeNull(),
  );
  expect(
    await screen.findByRole("button", {
      name: "Undo removing link to T-UB471",
    }),
  ).toBeTruthy();

  // Simulate an agent re-linking T-UB471 while SubAgentView remains mounted.
  await act(async () => {
    await client.setSubAgentTicketLink(
      chat.chat.id,
      "toolu_01bypass",
      "t-1",
      true,
    );
  });

  expect(
    await within(group).findByRole("button", {
      name: "Open T-UB471 Add OAuth PKCE callback",
    }),
  ).toBeTruthy();
  expect(
    screen.queryByRole("button", {
      name: "Undo removing link to T-UB471",
    }),
  ).toBeNull();
});

test("Main Chat linked chips render Plans and Tickets uniformly without auto badges and call removeLink on ×", async () => {
  const base = subAgentFixtures().finished;
  const chat: MockChat = {
    ...base,
    chat: {
      ...base.chat,
      links: [
        { kind: "plan", id: "p-1", title: "Autonomous linking" },
        {
          kind: "ticket",
          id: "t-1",
          reference: "T-UB555",
          title: "Display clickable Ticket chips",
          status: "In progress",
        },
      ],
    },
  };
  const client = await open(chat);
  const removeSpy = vi.spyOn(client, "removeLink");
  const detailsBtn = screen.getByRole("button", { name: /^Details/ });
  if (detailsBtn.getAttribute("aria-pressed") !== "true") {
    fireEvent.click(detailsBtn);
  }
  const details =
    screen.queryByRole("complementary", { name: "Chat details" }) ??
    (await screen.findByRole("dialog", { name: "Details" }));
  const group = within(details).getByRole("group", {
    name: "Linked records",
  });
  const planChip = within(group).getByRole("button", {
    name: "Open the Plan Autonomous linking",
  });
  const ticketChip = within(group).getByRole("button", {
    name: "Open T-UB555 Display clickable Ticket chips",
  });
  expect(planChip.textContent).toContain("Autonomous linking");
  expect(ticketChip.textContent).not.toMatch(/auto/i);

  fireEvent.contextMenu(ticketChip);
  fireEvent.click(
    await screen.findByRole("menuitem", {
      name: "Remove link",
    }),
  );
  expect(removeSpy).toHaveBeenCalledWith(chat.chat.id, {
    kind: "ticket",
    id: "t-1",
  });
});

test("Details Tickets serializes Undo behind an in-flight unlink so backend order stays consistent", async () => {
  const base = subAgentFixtures().finished;
  const chat: MockChat = {
    ...base,
    chat: {
      ...base.chat,
      sub_agents: base.chat.sub_agents.map((agent, index) =>
        index === 0
          ? {
              ...agent,
              linked_tickets: [
                {
                  id: "t-1",
                  reference: "T-UB471",
                  title: "Add OAuth PKCE callback",
                  status: "In progress",
                  trashed: false,
                },
              ],
            }
          : agent,
      ),
    },
  };
  const client = await open(chat);
  const originalSet = client.setSubAgentTicketLink.bind(client);
  let resolveFirstUnlink!: () => void;
  const firstUnlinkGate = new Promise<void>((resolve) => {
    resolveFirstUnlink = resolve;
  });
  const calls: Array<{ present: boolean }> = [];
  vi.spyOn(client, "setSubAgentTicketLink").mockImplementation(
    async (chatId, subAgentId, ticketId, present) => {
      calls.push({ present });
      if (!present && calls.length === 1) {
        await firstUnlinkGate;
      }
      await originalSet(chatId, subAgentId, ticketId, present);
    },
  );

  expandFoldedTurn();
  fireEvent.click(row(/^Sub-agent Find limiter bypasses/));
  await screen.findByRole("heading", { name: "Find limiter bypasses" });
  const details = await openSubAgentDetails();
  const group = within(details).getByRole("region", { name: "Tickets" });

  fireEvent.click(
    within(group).getByRole("button", {
      name: "Remove the link to T-UB471 Add OAuth PKCE callback",
    }),
  );
  const undoButton = await screen.findByRole("button", {
    name: "Undo removing link to T-UB471",
  });

  // Undo clicked while unlink is still in flight must NOT dispatch `true` yet.
  fireEvent.click(undoButton);
  expect(calls).toEqual([{ present: false }]);
  expect(
    within(group).getByRole("button", {
      name: "Open T-UB471 Add OAuth PKCE callback",
    }),
  ).toBeTruthy();

  // Once the first unlink finishes, the queued Undo runs after it and stays linked.
  await act(async () => {
    resolveFirstUnlink();
    await Promise.resolve();
  });

  await waitFor(() =>
    expect(calls).toEqual([{ present: false }, { present: true }]),
  );
  expect(
    await within(group).findByRole("button", {
      name: "Open T-UB471 Add OAuth PKCE callback",
    }),
  ).toBeTruthy();
  const opened = await client.openChat(
    chat.chat.id,
    new AbortController().signal,
  );
  const subAgent = opened.chat.sub_agents.find(
    (agent) => agent.id === "sa-bypass",
  );
  expect(subAgent?.linked_tickets?.map((ticket) => ticket.id)).toEqual(["t-1"]);
});

test("Details Tickets restores focus to the reappearing control when unlink or Undo fails", async () => {
  const base = subAgentFixtures().finished;
  const chat: MockChat = {
    ...base,
    chat: {
      ...base.chat,
      sub_agents: base.chat.sub_agents.map((agent, index) =>
        index === 0
          ? {
              ...agent,
              linked_tickets: [
                {
                  id: "t-1",
                  reference: "T-UB471",
                  title: "Add OAuth PKCE callback",
                  status: "In progress",
                  trashed: false,
                },
              ],
            }
          : agent,
      ),
    },
  };
  const client = await open(chat);
  const originalSet = client.setSubAgentTicketLink.bind(client);
  let failNextWrite: string | null = "Unlink failed";
  vi.spyOn(client, "setSubAgentTicketLink").mockImplementation(
    async (chatId, subAgentId, ticketId, present) => {
      if (failNextWrite) {
        const message = failNextWrite;
        failNextWrite = null;
        throw new Error(message);
      }
      await originalSet(chatId, subAgentId, ticketId, present);
    },
  );

  expandFoldedTurn();
  fireEvent.click(row(/^Sub-agent Find limiter bypasses/));
  await screen.findByRole("heading", { name: "Find limiter bypasses" });
  const details = await openSubAgentDetails();
  const initialGroup = within(details).getByRole("region", { name: "Tickets" });

  // 1. Failing unlink restores the chip and focuses it.
  fireEvent.click(
    within(initialGroup).getByRole("button", {
      name: "Remove the link to T-UB471 Add OAuth PKCE callback",
    }),
  );
  expect(await screen.findByRole("alert")).toBeTruthy();
  const restoredGroup = await within(details).findByRole("region", {
    name: "Tickets",
  });
  const restoredChip = within(restoredGroup).getByRole("button", {
    name: "Open T-UB471 Add OAuth PKCE callback",
  });
  expect(document.activeElement).toBe(restoredChip);

  // 2. Successful unlink then failing Undo restores Undo and focuses it.
  fireEvent.click(
    within(restoredGroup).getByRole("button", {
      name: "Remove the link to T-UB471 Add OAuth PKCE callback",
    }),
  );
  const undoButton = await screen.findByRole("button", {
    name: "Undo removing link to T-UB471",
  });
  failNextWrite = "Undo failed";
  fireEvent.click(undoButton);

  expect(await screen.findByText("Undo failed")).toBeTruthy();
  const restoredUndo = await screen.findByRole("button", {
    name: "Undo removing link to T-UB471",
  });
  expect(document.activeElement).toBe(restoredUndo);
});

test("Details Tickets keeps Ticket chip visible and free of suppression notice when both unlink and Undo fail", async () => {
  const base = subAgentFixtures().finished;
  const chat: MockChat = {
    ...base,
    chat: {
      ...base.chat,
      sub_agents: base.chat.sub_agents.map((agent, index) =>
        index === 0
          ? {
              ...agent,
              linked_tickets: [
                {
                  id: "t-1",
                  reference: "T-UB471",
                  title: "Add OAuth PKCE callback",
                  status: "In progress",
                  trashed: false,
                },
              ],
            }
          : agent,
      ),
    },
  };
  const client = await open(chat);
  let rejectUnlink!: (reason: unknown) => void;
  let rejectUndo!: (reason: unknown) => void;
  const unlinkPromise = new Promise<void>((_, reject) => {
    rejectUnlink = reject;
  });
  const undoPromise = new Promise<void>((_, reject) => {
    rejectUndo = reject;
  });
  let calls = 0;
  vi.spyOn(client, "setSubAgentTicketLink").mockImplementation(async () => {
    calls += 1;
    if (calls === 1) return unlinkPromise;
    return undoPromise;
  });

  expandFoldedTurn();
  fireEvent.click(row(/^Sub-agent Find limiter bypasses/));
  await screen.findByRole("heading", { name: "Find limiter bypasses" });
  const details = await openSubAgentDetails();
  const group = within(details).getByRole("region", { name: "Tickets" });

  fireEvent.click(
    within(group).getByRole("button", {
      name: "Remove the link to T-UB471 Add OAuth PKCE callback",
    }),
  );
  const undoButton = await screen.findByRole("button", {
    name: "Undo removing link to T-UB471",
  });
  fireEvent.click(undoButton);

  await act(async () => {
    rejectUnlink(new Error("Unlink failed"));
    rejectUndo(new Error("Undo also failed"));
    await Promise.allSettled([unlinkPromise, undoPromise]);
  });

  const restoredGroup = await within(details).findByRole("region", {
    name: "Tickets",
  });
  const restoredChip = within(restoredGroup).getByRole("button", {
    name: "Open T-UB471 Add OAuth PKCE callback",
  });
  expect(document.activeElement).toBe(restoredChip);
  expect(screen.queryByText(/Removed the link to/)).toBeNull();
  expect(
    screen.queryByRole("button", { name: "Undo removing link to T-UB471" }),
  ).toBeNull();
  expect(await screen.findByText("Undo also failed")).toBeTruthy();
});

test("Details Tickets marks the Ticket open beside the Chat with aria-current", async () => {
  const base = subAgentFixtures().running;
  const linked = [
    {
      id: "t-1",
      reference: "T-UB471",
      title: "Add OAuth PKCE callback",
      status: "In progress",
      trashed: false,
    },
    {
      id: "t-2",
      reference: "T-UB472",
      title: "Old trashed ticket",
      status: "Todo",
      trashed: true,
    },
  ];
  const chat: MockChat = {
    ...base,
    chat: {
      ...base.chat,
      sub_agents: base.chat.sub_agents.map((agent, index) =>
        index === 0 ? { ...agent, linked_tickets: linked } : agent,
      ),
    },
  };
  const client = createMockChatClient({ chats: [chat] });
  const snapshot = await client.openChat(
    chat.chat.id,
    new AbortController().signal,
  );
  const tabStore = createOwnerTabsRegistry().forOwner({
    kind: "chat",
    id: chat.chat.id,
  });
  function SidebarHarness() {
    const returnFocus = useRef<HTMLButtonElement>(null);
    return (
      <RightChatSidebar
        id="details-test"
        snapshot={snapshot}
        branches={
          agentBranches(snapshot.chat.sub_agents, snapshot.items).branches
        }
        selected={chat.chat.sub_agents[0]!.id}
        select={() => {}}
        close={() => {}}
        open
        beside={false}
        detailsMode="column"
        inspecting={false}
        openedFromDetails={false}
        compact={false}
        maximized={false}
        drawerHost={null}
        returnFocus={returnFocus}
        tabStore={tabStore}
        onPreview={() => {}}
        onBackToDetails={() => {}}
        onToggleMaximize={() => {}}
        onCloseInspector={() => {}}
      />
    );
  }
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <TestReads>
          <BesideTicket.Provider value="T-UB471">
            <SidebarHarness />
          </BesideTicket.Provider>
        </TestReads>
      </ChatProvider>
    </ChatClientContext>,
  );
  const group = screen.getByRole("region", { name: "Tickets" });
  expect(
    within(group)
      .getByRole("button", {
        name: "Open T-UB471 Add OAuth PKCE callback",
      })
      .getAttribute("aria-current"),
  ).toBe("true");
  const trashedRow = within(group).getByRole("button", {
    name: "Open T-UB472 Old trashed ticket (in Trash)",
  });
  expect(trashedRow.getAttribute("aria-current")).toBeNull();
  expect(trashedRow.hasAttribute("data-trashed")).toBe(true);
  expect(within(trashedRow).getByText("(in Trash)")).toBeTruthy();
});

test("Details Tickets does not resurrect a failed-unlink chip after the Chat removes the Ticket", async () => {
  const base = subAgentFixtures().finished;
  const chat: MockChat = {
    ...base,
    chat: {
      ...base.chat,
      sub_agents: base.chat.sub_agents.map((agent, index) =>
        index === 0
          ? {
              ...agent,
              linked_tickets: [
                {
                  id: "t-1",
                  reference: "T-UB471",
                  title: "Add OAuth PKCE callback",
                  status: "In progress",
                  trashed: false,
                },
              ],
            }
          : agent,
      ),
    },
  };
  const client = await open(chat);
  const originalSet = client.setSubAgentTicketLink.bind(client);
  let failOnce = true;
  vi.spyOn(client, "setSubAgentTicketLink").mockImplementation(
    async (chatId, subAgentId, ticketId, present) => {
      if (failOnce) {
        failOnce = false;
        throw new Error("Unlink failed while linked");
      }
      await originalSet(chatId, subAgentId, ticketId, present);
    },
  );

  expandFoldedTurn();
  fireEvent.click(row(/^Sub-agent Find limiter bypasses/));
  await screen.findByRole("heading", { name: "Find limiter bypasses" });
  await openSubAgentDetails();

  fireEvent.click(
    screen.getByRole("button", {
      name: "Remove the link to T-UB471 Add OAuth PKCE callback",
    }),
  );
  expect(await screen.findByText("Unlink failed while linked")).toBeTruthy();
  expect(
    screen.getByRole("button", {
      name: "Open T-UB471 Add OAuth PKCE callback",
    }),
  ).toBeTruthy();

  // Now the Chat actually removes T-UB471; no stale rollback chip may reappear.
  await act(async () => {
    await originalSet(chat.chat.id, "toolu_01bypass", "t-1", false);
  });

  await waitFor(() =>
    expect(
      screen.queryByRole("button", {
        name: /^Open T-UB471/,
      }),
    ).toBeNull(),
  );
});

test("Details Tickets keeps a newer Ticket's Undo action intact when an older Undo fails", async () => {
  const base = subAgentFixtures().finished;
  const chat: MockChat = {
    ...base,
    chat: {
      ...base.chat,
      sub_agents: base.chat.sub_agents.map((agent, index) =>
        index === 0
          ? {
              ...agent,
              linked_tickets: [
                {
                  id: "t-1",
                  reference: "T-UB471",
                  title: "Add OAuth PKCE callback",
                  status: "In progress",
                  trashed: false,
                },
                {
                  id: "t-2",
                  reference: "T-UB472",
                  title: "Persist named credentials",
                  status: "Todo",
                  trashed: false,
                },
              ],
            }
          : agent,
      ),
    },
  };
  const client = await open(chat);
  const originalSet = client.setSubAgentTicketLink.bind(client);
  let rejectUndoA!: (reason: unknown) => void;
  const undoAPromise = new Promise<void>((_, reject) => {
    rejectUndoA = reject;
  });
  vi.spyOn(client, "setSubAgentTicketLink").mockImplementation(
    async (chatId, subAgentId, ticketId, present) => {
      if (ticketId === "t-1" && present) {
        return undoAPromise;
      }
      await originalSet(chatId, subAgentId, ticketId, present);
    },
  );

  expandFoldedTurn();
  fireEvent.click(row(/^Sub-agent Find limiter bypasses/));
  await screen.findByRole("heading", { name: "Find limiter bypasses" });
  await openSubAgentDetails();

  // 1. Unlink A, then click Undo A (stays in flight).
  fireEvent.click(
    screen.getByRole("button", {
      name: "Remove the link to T-UB471 Add OAuth PKCE callback",
    }),
  );
  const undoAButton = await screen.findByRole("button", {
    name: "Undo removing link to T-UB471",
  });
  fireEvent.click(undoAButton);

  // 2. While Undo A waits, unlink B cleanly -> B owns the Undo banner and focus.
  fireEvent.click(
    screen.getByRole("button", {
      name: "Remove the link to T-UB472 Persist named credentials",
    }),
  );
  const undoBButton = await screen.findByRole("button", {
    name: "Undo removing link to T-UB472",
  });
  expect(document.activeElement).toBe(undoBButton);

  // 3. Reject Undo A: A's chip hides independently while B's Undo banner and focus stay intact.
  await act(async () => {
    rejectUndoA(new Error("Undo A failed"));
    await undoAPromise.catch(() => undefined);
  });

  expect(await screen.findByText("Undo A failed")).toBeTruthy();
  await waitFor(() =>
    expect(
      screen.queryByRole("button", {
        name: /^Open T-UB471/,
      }),
    ).toBeNull(),
  );
  const survivingUndoB = screen.getByRole("button", {
    name: "Undo removing link to T-UB472",
  });
  expect(document.activeElement).toBe(survivingUndoB);

  fireEvent.click(survivingUndoB);
  expect(
    await screen.findByRole("button", {
      name: "Open T-UB472 Persist named credentials",
    }),
  ).toBeTruthy();
});

test("Details Tickets shows pending wording until confirmed and keeps an undone chip visible while the unlink settles", async () => {
  const base = subAgentFixtures().finished;
  const chat: MockChat = {
    ...base,
    chat: {
      ...base.chat,
      sub_agents: base.chat.sub_agents.map((agent, index) =>
        index === 0
          ? {
              ...agent,
              linked_tickets: [
                {
                  id: "t-1",
                  reference: "T-UB471",
                  title: "Add OAuth PKCE callback",
                  status: "In progress",
                  trashed: false,
                },
                {
                  id: "t-2",
                  reference: "T-UB472",
                  title: "Persist named credentials",
                  status: "Todo",
                  trashed: false,
                },
              ],
            }
          : agent,
      ),
    },
  };
  const client = await open(chat);
  const originalSet = client.setSubAgentTicketLink.bind(client);
  const pendingWrites: Array<() => void> = [];
  vi.spyOn(client, "setSubAgentTicketLink").mockImplementation(
    (chatId, subAgentId, ticketId, present) =>
      new Promise<void>((resolve, reject) => {
        pendingWrites.push(() => {
          originalSet(chatId, subAgentId, ticketId, present).then(
            resolve,
            reject,
          );
        });
      }),
  );

  expandFoldedTurn();
  fireEvent.click(row(/^Sub-agent Find limiter bypasses/));
  await screen.findByRole("heading", { name: "Find limiter bypasses" });
  await openSubAgentDetails();

  // 1. Slow unlink of T-UB472 shows pending wording before resolution, then confirmed suppression wording.
  fireEvent.click(
    screen.getByRole("button", {
      name: "Remove the link to T-UB472 Persist named credentials",
    }),
  );
  const undoStrip = (await screen.findByText(/Removing the link to/)).closest(
    '[role="status"]',
  ) as HTMLElement;
  expect(undoStrip.textContent).toContain("Removing the link to T-UB472");
  expect(undoStrip.textContent).not.toContain("Removed the link to");
  expect(pendingWrites).toHaveLength(1);

  await act(async () => {
    pendingWrites.shift()!();
    await Promise.resolve();
  });
  await waitFor(() =>
    expect(undoStrip.textContent).toContain(
      "Removed the link to T-UB472 · Auto-relink suppressed",
    ),
  );

  // 2. Unlink T-UB471, click Undo BEFORE unlink resolves -> when unlink commits and removes
  //    T-UB471 from props, the chip must stay visible until Undo finishes too.
  fireEvent.click(
    screen.getByRole("button", {
      name: "Remove the link to T-UB471 Add OAuth PKCE callback",
    }),
  );
  const undoButton = await screen.findByRole("button", {
    name: "Undo removing link to T-UB471",
  });
  fireEvent.click(undoButton);
  expect(
    screen.getByRole("button", {
      name: "Open T-UB471 Add OAuth PKCE callback",
    }),
  ).toBeTruthy();

  await act(async () => {
    pendingWrites.shift()!();
    await Promise.resolve();
  });
  expect(
    screen.getByRole("button", {
      name: "Open T-UB471 Add OAuth PKCE callback",
    }),
  ).toBeTruthy();

  await act(async () => {
    pendingWrites.shift()!();
    await Promise.resolve();
  });
  expect(
    await screen.findByRole("button", {
      name: "Open T-UB471 Add OAuth PKCE callback",
    }),
  ).toBeTruthy();
});

test("Details Tickets does not steal focus from another Ticket when a background unlink or Undo fails, and drops stale chips on external removal", async () => {
  const base = subAgentFixtures().finished;
  const chat: MockChat = {
    ...base,
    chat: {
      ...base.chat,
      sub_agents: base.chat.sub_agents.map((agent, index) =>
        index === 0
          ? {
              ...agent,
              linked_tickets: [
                {
                  id: "t-1",
                  reference: "T-UB471",
                  title: "Add OAuth PKCE callback",
                  status: "In progress",
                  trashed: false,
                },
                {
                  id: "t-2",
                  reference: "T-UB472",
                  title: "Persist named credentials",
                  status: "Todo",
                  trashed: false,
                },
              ],
            }
          : agent,
      ),
    },
  };
  const client = await open(chat);
  const originalSet = client.setSubAgentTicketLink.bind(client);
  let rejectUnlink1!: (reason: unknown) => void;
  let rejectUndo1!: (reason: unknown) => void;
  let rejectUnlinkExternal!: (reason: unknown) => void;
  let step = 0;
  vi.spyOn(client, "setSubAgentTicketLink").mockImplementation(
    async (chatId, subAgentId, ticketId, present) => {
      step += 1;
      if (step === 1) {
        return new Promise<void>((_, reject) => {
          rejectUnlink1 = reject;
        });
      }
      if (step === 2) {
        await originalSet(chatId, subAgentId, ticketId, present);
        return;
      }
      if (step === 3) {
        return new Promise<void>((_, reject) => {
          rejectUndo1 = reject;
        });
      }
      if (step === 4) {
        return new Promise<void>((_, reject) => {
          rejectUnlinkExternal = reject;
        });
      }
      await originalSet(chatId, subAgentId, ticketId, present);
    },
  );

  expandFoldedTurn();
  fireEvent.click(row(/^Sub-agent Find limiter bypasses/));
  await screen.findByRole("heading", { name: "Find limiter bypasses" });
  await openSubAgentDetails();

  // 1. Start unlink T-UB471, move focus to T-UB472, then fail unlink -> focus stays on T-UB472.
  fireEvent.click(
    screen.getByRole("button", {
      name: "Remove the link to T-UB471 Add OAuth PKCE callback",
    }),
  );
  const secondChip = screen.getByRole("button", {
    name: "Open T-UB472 Persist named credentials",
  });
  secondChip.focus();
  expect(document.activeElement).toBe(secondChip);
  await act(async () => {
    rejectUnlink1(new Error("Unlink network error"));
    await Promise.resolve();
  });
  expect(await screen.findByText("Unlink network error")).toBeTruthy();
  expect(document.activeElement).toBe(secondChip);

  // 2. Unlink T-UB471 succeeds, click Undo, move focus to T-UB472, then fail Undo -> focus stays on T-UB472.
  fireEvent.click(
    screen.getByRole("button", {
      name: "Remove the link to T-UB471 Add OAuth PKCE callback",
    }),
  );
  const undoButton = await screen.findByRole("button", {
    name: "Undo removing link to T-UB471",
  });
  const undoStrip = undoButton.closest('[role="status"]') as HTMLElement;
  await waitFor(() =>
    expect(undoStrip.textContent).toContain("Removed the link to"),
  );
  fireEvent.click(undoButton);
  secondChip.focus();
  await act(async () => {
    rejectUndo1(new Error("Undo network error"));
    await Promise.resolve();
  });
  expect(await screen.findByText("Undo network error")).toBeTruthy();
  expect(document.activeElement).toBe(secondChip);

  // 3. Re-link T-UB471 via another writer, start unlink (fails), remove T-UB472 from props
  //    via another writer while unlink T-UB472 is pending -> no stale chip remains on reject.
  fireEvent.click(
    screen.getByRole("button", {
      name: "Remove the link to T-UB472 Persist named credentials",
    }),
  );
  await act(async () => {
    await originalSet(chat.chat.id, "toolu_01bypass", "t-2", false);
  });
  await act(async () => {
    rejectUnlinkExternal(new Error("External already removed"));
    await Promise.resolve();
  });
  expect(await screen.findByText("External already removed")).toBeTruthy();
  expect(screen.queryByRole("button", { name: /^Open T-UB472/ })).toBeNull();
  expect(screen.queryByText(/Removed the link to/)).toBeNull();
});

test("Details Tickets serializes link writes across view unmount and remount for the same agent and Ticket", async () => {
  const base = subAgentFixtures().finished;
  const chat: MockChat = {
    ...base,
    chat: {
      ...base.chat,
      sub_agents: base.chat.sub_agents.map((agent, index) =>
        index === 0
          ? {
              ...agent,
              linked_tickets: [
                {
                  id: "t-1",
                  reference: "T-UB471",
                  title: "Add OAuth PKCE callback",
                  status: "In progress",
                  trashed: false,
                },
              ],
            }
          : agent,
      ),
    },
  };
  const client = await open(chat);
  const originalSet = client.setSubAgentTicketLink.bind(client);
  let releaseFirstUnlink!: () => void;
  const firstUnlinkGate = new Promise<void>((resolve) => {
    releaseFirstUnlink = resolve;
  });
  const calls: Array<{ present: boolean }> = [];
  vi.spyOn(client, "setSubAgentTicketLink").mockImplementation(
    async (chatId, subAgentId, ticketId, present) => {
      calls.push({ present });
      if (calls.length === 1) {
        await firstUnlinkGate;
      }
      await originalSet(chatId, subAgentId, ticketId, present);
    },
  );

  // Mount 1 clicks unlink, then navigates away before it finishes.
  expandFoldedTurn();
  fireEvent.click(row(/^Sub-agent Find limiter bypasses/));
  await screen.findByRole("heading", { name: "Find limiter bypasses" });
  await openSubAgentDetails();
  fireEvent.click(
    screen.getByRole("button", {
      name: "Remove the link to T-UB471 Add OAuth PKCE callback",
    }),
  );
  expect(calls).toEqual([{ present: false }]);

  fireEvent.click(
    screen.getByRole("button", { name: "Back to Review the rate limiter" }),
  );
  await screen.findByRole("heading", { name: chat.chat.title });

  // Mount 2 re-opens while the first unlink is still pending, clicks unlink then Undo:
  // new writes must wait for Mount 1's unlink rather than committing out of order.
  expandFoldedTurn();
  fireEvent.click(row(/^Sub-agent Find limiter bypasses/));
  await screen.findByRole("heading", { name: "Find limiter bypasses" });
  fireEvent.click(
    screen.getByRole("button", {
      name: "Remove the link to T-UB471 Add OAuth PKCE callback",
    }),
  );
  fireEvent.click(
    await screen.findByRole("button", {
      name: "Undo removing link to T-UB471",
    }),
  );
  expect(calls).toEqual([{ present: false }]);

  await act(async () => {
    releaseFirstUnlink();
    await Promise.resolve();
  });

  await waitFor(() =>
    expect(calls).toEqual([
      { present: false },
      { present: false },
      { present: true },
    ]),
  );
  const opened = await client.openChat(
    chat.chat.id,
    new AbortController().signal,
  );
  const agent = opened.chat.sub_agents.find((a) => a.id === "sa-bypass");
  expect(agent?.linked_tickets?.map((ticket) => ticket.id)).toEqual(["t-1"]);
});

test("Details Tickets retains pending Undo overlay when another Ticket changes before the unlink snapshot arrives", async () => {
  const base = subAgentFixtures().finished;
  const chat: MockChat = {
    ...base,
    chat: {
      ...base.chat,
      sub_agents: base.chat.sub_agents.map((agent, index) =>
        index === 0
          ? {
              ...agent,
              linked_tickets: [
                {
                  id: "t-1",
                  reference: "T-UB471",
                  title: "Add OAuth PKCE callback",
                  status: "In progress",
                  trashed: false,
                },
                {
                  id: "t-2",
                  reference: "T-UB472",
                  title: "Persist named credentials",
                  status: "Todo",
                  trashed: false,
                },
              ],
            }
          : agent,
      ),
    },
  };
  const client = await open(chat);
  const originalSet = client.setSubAgentTicketLink.bind(client);
  const pending: Array<() => Promise<void>> = [];
  vi.spyOn(client, "setSubAgentTicketLink").mockImplementation(
    (chatId, subAgentId, ticketId, present) =>
      new Promise<void>((resolve, reject) => {
        pending.push(async () => {
          try {
            await originalSet(chatId, subAgentId, ticketId, present);
            resolve();
          } catch (reason) {
            reject(reason);
          }
        });
      }),
  );

  expandFoldedTurn();
  fireEvent.click(row(/^Sub-agent Find limiter bypasses/));
  await screen.findByRole("heading", { name: "Find limiter bypasses" });
  await openSubAgentDetails();

  // 1. Unlink T-UB471 and press Undo before the unlink commits.
  fireEvent.click(
    screen.getByRole("button", {
      name: "Remove the link to T-UB471 Add OAuth PKCE callback",
    }),
  );
  fireEvent.click(
    await screen.findByRole("button", {
      name: "Undo removing link to T-UB471",
    }),
  );
  expect(pending).toHaveLength(1);
  expect(
    screen.getByRole("button", {
      name: "Open T-UB471 Add OAuth PKCE callback",
    }),
  ).toBeTruthy();

  // 2. Another Ticket (T-UB472) changes in props BEFORE T-UB471's unlink snapshot arrives.
  await act(async () => {
    await originalSet(chat.chat.id, "toolu_01bypass", "t-2", false);
  });
  await waitFor(() =>
    expect(screen.queryByRole("button", { name: /^Open T-UB472/ })).toBeNull(),
  );
  expect(
    screen.getByRole("button", {
      name: "Open T-UB471 Add OAuth PKCE callback",
    }),
  ).toBeTruthy();

  // 3. Releasing T-UB471's unlink removes t-1 from props; the retained overlay keeps
  //    the chip visible with no gap until Undo also commits.
  await act(async () => {
    await pending.shift()!();
  });
  expect(
    screen.getByRole("button", {
      name: "Open T-UB471 Add OAuth PKCE callback",
    }),
  ).toBeTruthy();

  // 4. Releasing T-UB471's Undo restores t-1 in props, and subsequent external removal
  //    clears it cleanly without resurrecting a stale overlay.
  await act(async () => {
    await pending.shift()!();
  });
  expect(
    await screen.findByRole("button", {
      name: "Open T-UB471 Add OAuth PKCE callback",
    }),
  ).toBeTruthy();

  await act(async () => {
    await originalSet(chat.chat.id, "toolu_01bypass", "t-1", false);
  });
  await waitFor(() =>
    expect(screen.queryByRole("button", { name: /^Open T-UB471/ })).toBeNull(),
  );
});

test("Details Tickets keeps pending Undo banner across an external re-link until unlink settles, then dismisses on a later re-link", async () => {
  const base = subAgentFixtures().finished;
  const chat: MockChat = {
    ...base,
    chat: {
      ...base.chat,
      sub_agents: base.chat.sub_agents.map((agent, index) =>
        index === 0
          ? {
              ...agent,
              linked_tickets: [
                {
                  id: "t-1",
                  reference: "T-UB471",
                  title: "Add OAuth PKCE callback",
                  status: "In progress",
                  trashed: false,
                },
              ],
            }
          : agent,
      ),
    },
  };
  const client = await open(chat);
  const originalSet = client.setSubAgentTicketLink.bind(client);
  let releaseUnlink!: () => Promise<void>;
  const unlinkDone = new Promise<void>((resolve) => {
    releaseUnlink = async () => {
      await originalSet(chat.chat.id, "toolu_01bypass", "t-1", false);
      resolve();
    };
  });
  vi.spyOn(client, "setSubAgentTicketLink").mockImplementation(async () => {
    await unlinkDone;
  });

  expandFoldedTurn();
  fireEvent.click(row(/^Sub-agent Find limiter bypasses/));
  await screen.findByRole("heading", { name: "Find limiter bypasses" });
  await openSubAgentDetails();

  fireEvent.click(
    screen.getByRole("button", {
      name: "Remove the link to T-UB471 Add OAuth PKCE callback",
    }),
  );
  expect(screen.getByText(/Removing the link to/)).toBeTruthy();

  // Another writer removes and re-links T-UB471 before the local unlink settles.
  await act(async () => {
    await originalSet(chat.chat.id, "toolu_01bypass", "t-1", false);
  });
  await act(async () => {
    await originalSet(chat.chat.id, "toolu_01bypass", "t-1", true);
  });
  expect(screen.getByText(/Removing the link to/)).toBeTruthy();
  expect(
    screen.getByRole("button", { name: "Undo removing link to T-UB471" }),
  ).toBeTruthy();

  // Local unlink finishes and confirms suppression with Undo still available.
  await act(async () => {
    await releaseUnlink();
  });
  const undoBanner = screen
    .getByRole("button", { name: "Undo removing link to T-UB471" })
    .closest('[role="status"]') as HTMLElement;
  await waitFor(() =>
    expect(undoBanner.textContent).toContain(
      "Removed the link to T-UB471 · Auto-relink suppressed",
    ),
  );
  expect(
    screen.getByRole("button", { name: "Undo removing link to T-UB471" }),
  ).toBeTruthy();

  // A later explicit re-link after settling dismisses the confirmed Undo banner.
  await act(async () => {
    await originalSet(chat.chat.id, "toolu_01bypass", "t-1", true);
  });
  expect(screen.queryByText(/Removed the link to/)).toBeNull();
  expect(
    await screen.findByRole("button", {
      name: "Open T-UB471 Add OAuth PKCE callback",
    }),
  ).toBeTruthy();
});

test("Details Tickets skips queued sub-agent link writes after Workspace replacement", async () => {
  const base = subAgentFixtures().finished;
  const chat: MockChat = {
    ...base,
    chat: {
      ...base.chat,
      sub_agents: base.chat.sub_agents.map((agent, index) =>
        index === 0
          ? {
              ...agent,
              linked_tickets: [
                {
                  id: "t-1",
                  reference: "T-UB471",
                  title: "Add OAuth PKCE callback",
                  status: "In progress",
                  trashed: false,
                },
              ],
            }
          : agent,
      ),
    },
  };
  const client = createMockChatClient({ chats: [chat] });
  const originalSet = client.setSubAgentTicketLink.bind(client);
  const pending: Array<() => Promise<void>> = [];
  const spy = vi.spyOn(client, "setSubAgentTicketLink").mockImplementation(
    (chatId, subAgentId, ticketId, present) =>
      new Promise<void>((resolve, reject) => {
        pending.push(async () => {
          try {
            await originalSet(chatId, subAgentId, ticketId, present);
            resolve();
          } catch (reason) {
            reject(reason);
          }
        });
      }),
  );

  function WorkspaceSwitch() {
    const { replaceWorkspace } = useChatFeature();
    return (
      <button type="button" onClick={() => replaceWorkspace?.()}>
        Replace workspace
      </button>
    );
  }

  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <TestReads>
          <WorkspaceSwitch />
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
  expandFoldedTurn();
  fireEvent.click(row(/^Sub-agent Find limiter bypasses/));
  await screen.findByRole("heading", { name: "Find limiter bypasses" });
  await openSubAgentDetails();

  // Unlink T-UB471 and queue Undo behind the pending unlink.
  fireEvent.click(
    screen.getByRole("button", {
      name: "Remove the link to T-UB471 Add OAuth PKCE callback",
    }),
  );
  fireEvent.click(
    await screen.findByRole("button", {
      name: "Undo removing link to T-UB471",
    }),
  );
  expect(spy).toHaveBeenCalledTimes(1);

  // Replace the Workspace before the pending unlink completes, then settle the first call.
  fireEvent.click(screen.getByRole("button", { name: "Replace workspace" }));
  await act(async () => {
    await pending.shift()!();
    await Promise.resolve();
  });

  expect(spy).toHaveBeenCalledTimes(1);
});

test("Details Tickets moves focus to surviving Undo control when rollback removes a focused restored chip owned by an earlier Undo", async () => {
  const base = subAgentFixtures().finished;
  const chat: MockChat = {
    ...base,
    chat: {
      ...base.chat,
      sub_agents: base.chat.sub_agents.map((agent, index) =>
        index === 0
          ? {
              ...agent,
              linked_tickets: [
                {
                  id: "t-1",
                  reference: "T-UB471",
                  title: "Add OAuth PKCE callback",
                  status: "In progress",
                  trashed: false,
                },
                {
                  id: "t-2",
                  reference: "T-UB472",
                  title: "Persist named credentials",
                  status: "Todo",
                  trashed: false,
                },
              ],
            }
          : agent,
      ),
    },
  };
  const client = createMockChatClient({ chats: [chat] });
  const originalSet = client.setSubAgentTicketLink.bind(client);
  const pending: Array<{
    resolve: () => Promise<void>;
    reject: (reason: unknown) => void;
  }> = [];
  vi.spyOn(client, "setSubAgentTicketLink").mockImplementation(
    (chatId, subAgentId, ticketId, present) =>
      new Promise<void>((resolve, reject) => {
        pending.push({
          resolve: async () => {
            await originalSet(chatId, subAgentId, ticketId, present);
            resolve();
          },
          reject,
        });
      }),
  );

  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <TestReads>
          <button type="button">Outside control</button>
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
  expandFoldedTurn();
  fireEvent.click(row(/^Sub-agent Find limiter bypasses/));
  await screen.findByRole("heading", { name: "Find limiter bypasses" });
  await openSubAgentDetails();

  // 1. Unlink T-UB471 and let it settle cleanly.
  fireEvent.click(
    screen.getByRole("button", {
      name: "Remove the link to T-UB471 Add OAuth PKCE callback",
    }),
  );
  await act(async () => {
    await pending.shift()!.resolve();
  });
  const undoA = await screen.findByRole("button", {
    name: "Undo removing link to T-UB471",
  });

  // 2. Click Undo for T-UB471 (pending), then unlink T-UB472 (pending, now owns Undo banner).
  fireEvent.click(undoA);
  const restoredA = await screen.findByRole("button", {
    name: "Open T-UB471 Add OAuth PKCE callback",
  });
  fireEvent.click(
    screen.getByRole("button", {
      name: "Remove the link to T-UB472 Persist named credentials",
    }),
  );
  const undoB = await screen.findByRole("button", {
    name: "Undo removing link to T-UB472",
  });

  // 3. Move keyboard focus to A's restored chip, then fail Undo A.
  act(() => {
    restoredA.focus();
  });
  expect(document.activeElement).toBe(restoredA);

  await act(async () => {
    pending.shift()!.reject(new Error("Undo A failed"));
    await Promise.resolve();
  });

  expect(screen.queryByRole("button", { name: /^Open T-UB471/ })).toBeNull();
  expect(
    screen.getByRole("button", { name: "Undo removing link to T-UB472" }),
  ).toBe(undoB);
  expect(document.activeElement).toBe(undoB);
  expect(await screen.findByText("Undo A failed")).toBeTruthy();

  // 4. Failing B's unlink? Resolve B's unlink cleanly, undo B while focus is elsewhere,
  //    then fail Undo B: focus must stay on Outside control untouched.
  await act(async () => {
    await pending.shift()!.resolve();
  });
  fireEvent.click(
    await screen.findByRole("button", {
      name: "Undo removing link to T-UB472",
    }),
  );
  const outside = screen.getByRole("button", { name: "Outside control" });
  act(() => {
    outside.focus();
  });
  expect(document.activeElement).toBe(outside);

  await act(async () => {
    pending.shift()!.reject(new Error("Undo B failed"));
    await Promise.resolve();
  });
  expect(document.activeElement).toBe(outside);
  expect(await screen.findByText("Undo B failed")).toBeTruthy();
});

test("Details follows the selected row: main Chat shows Files/Plan/Context, sub-agent shows About this sub-agent, its own Files, and its own Tickets with Remove and Undo", async () => {
  const base = subAgentFixtures().running;
  const subA = base.chat.sub_agents[0]!;
  const subB = base.chat.sub_agents[1]!;
  const chat: MockChat = {
    ...base,
    chat: {
      ...base.chat,
      context: {
        used: 18_000,
        window: 200_000,
        categories: [],
        at: 1_700_000_000_000,
      },
      sub_agents: [
        {
          ...subA,
          type: "Explore",
          model: "Claude Haiku 4.5",
          steps_count: 7,
          usage: { total_tokens: 14_200 },
          folder: "/work/wt-sub-a",
          files: [
            {
              path: "src/sub-a.ts",
              open_path: "/work/limiter/src/sub-a.ts",
              kind: "modified",
              added_lines: 4,
              removed_lines: 1,
              confirmed: true,
            },
          ],
          linked_tickets: [
            {
              id: "t-sa-1",
              reference: "T-UB601",
              title: "Retry payment receipt check",
              status: "In progress",
              trashed: false,
            },
          ],
        },
        {
          ...subB,
          type: undefined,
          model: undefined,
          steps_count: 0,
          usage: undefined,
          folder: base.chat.folder.path,
          files: [],
          linked_tickets: [],
        },
        ...base.chat.sub_agents.slice(2),
      ],
    },
    items: [
      ...(base.items ?? []),
      {
        id: "main-files",
        at: "2026-12-01T10:00:00Z",
        kind: "files",
        turn_id: "t1",
        state: "ended",
        files: [
          {
            path: "src/main-only.ts",
            open_path: "/work/limiter/src/main-only.ts",
            kind: "modified",
            added_lines: 9,
            removed_lines: 2,
            confirmed: true,
          },
        ],
      },
      {
        id: "main-plan",
        at: "2026-12-01T10:00:05Z",
        kind: "plan",
        turn_id: "t1",
        state: "running",
        steps: [
          {
            text: "Confirm the original receipt",
            status: "in_progress",
          },
        ],
      },
    ],
  };
  const client = await open(chat);
  const setLink = vi.spyOn(client, "setSubAgentTicketLink");
  const layout = document.querySelector(".chat-layout") as HTMLElement;
  Object.defineProperty(layout, "clientWidth", {
    configurable: true,
    value: 1400,
  });
  Object.defineProperty(layout, "getBoundingClientRect", {
    configurable: true,
    value: () =>
      ({
        width: 1400,
        height: 900,
        top: 0,
        left: 0,
        right: 1400,
        bottom: 900,
        x: 0,
        y: 0,
        toJSON() {},
      }) as DOMRect,
  });
  act(() => {
    for (const cb of watchingAll.get(layout) ?? []) {
      cb(
        [
          {
            target: layout,
            contentRect: { width: 1400, height: 900 },
          } as unknown as ResizeObserverEntry,
        ],
        {} as ResizeObserver,
      );
    }
  });

  const header = document.querySelector("[data-chat-header]") as HTMLElement;
  const detailsBtn = await within(header).findByRole("button", {
    name: /^Details/,
  });
  expect(detailsBtn.getAttribute("aria-pressed")).toBe("false");
  fireEvent.click(detailsBtn);
  const details = await screen.findByRole("complementary", {
    name: "Chat details",
  });

  // Main Chat selected: Files, Plan, and Context are shown.
  expect(
    within(details).getByRole("region", { name: "Activity" }),
  ).toBeTruthy();
  expect(within(details).getByRole("region", { name: "Files" })).toBeTruthy();
  expect(within(details).getByText("main-only.ts")).toBeTruthy();
  expect(within(details).getByRole("region", { name: "Plan" })).toBeTruthy();
  expect(within(details).getByRole("region", { name: "Context" })).toBeTruthy();

  // Select sub-agent A from Activity tree.
  fireEvent.click(
    within(details).getByRole("button", {
      name: new RegExp(`^${subA.title}`),
    }),
  );

  // Activity stays on top; main Chat sections and old L1 context row are gone.
  expect(
    within(details).getByRole("region", { name: "Activity" }),
  ).toBeTruthy();
  expect(within(details).queryByRole("region", { name: "Plan" })).toBeNull();
  expect(within(details).queryByRole("region", { name: "Context" })).toBeNull();
  expect(within(details).queryByText("main-only.ts")).toBeNull();

  // "About this sub-agent" shows non-empty rows including differing Folder.
  const about = within(details).getByRole("region", {
    name: "About this sub-agent",
  });
  expect(within(about).getByText("Type")).toBeTruthy();
  expect(within(about).getByText("Explore")).toBeTruthy();
  expect(within(about).getByText("Model")).toBeTruthy();
  expect(within(about).getByText("Claude Haiku 4.5")).toBeTruthy();
  expect(within(about).getByText("Started")).toBeTruthy();
  expect(within(about).getByText("Steps")).toBeTruthy();
  expect(within(about).getByText("7")).toBeTruthy();
  expect(within(about).getByText("Tokens")).toBeTruthy();
  expect(within(about).getByText("14k")).toBeTruthy();
  expect(within(about).getByText("Folder")).toBeTruthy();
  expect(within(about).getByText("/work/wt-sub-a")).toBeTruthy();

  // Sub-agent A's own Files only.
  const files = within(details).getByRole("region", { name: "Files" });
  expect(within(files).getByText("sub-a.ts")).toBeTruthy();

  // Sub-agent A's own Tickets with same row + context menu + Remove and Undo.
  const tickets = within(details).getByRole("region", { name: "Tickets" });
  const row = within(tickets).getByRole("button", {
    name: "Open T-UB601 Retry payment receipt check",
  });
  fireEvent.contextMenu(row);
  fireEvent.click(await screen.findByRole("menuitem", { name: "Remove link" }));
  const agentKey = subA.native_id ?? subA.id;
  expect(setLink).toHaveBeenCalledWith(chat.chat.id, agentKey, "t-sa-1", false);
  const undo = await within(tickets).findByRole("button", {
    name: "Undo removing link to T-UB601",
  });
  fireEvent.click(undo);
  expect(setLink).toHaveBeenLastCalledWith(
    chat.chat.id,
    agentKey,
    "t-sa-1",
    true,
  );
  expect(
    await within(tickets).findByRole("button", {
      name: "Open T-UB601 Retry payment receipt check",
    }),
  ).toBeTruthy();

  // Select sub-agent B: empty rows and matching Folder are omitted; no Files/Tickets sections.
  fireEvent.click(
    within(details).getByRole("button", {
      name: new RegExp(`^${subB.title}`),
    }),
  );
  const aboutB = within(details).getByRole("region", {
    name: "About this sub-agent",
  });
  expect(within(aboutB).queryByText("Type")).toBeNull();
  expect(within(aboutB).queryByText("Model")).toBeNull();
  expect(within(aboutB).queryByText("Steps")).toBeNull();
  expect(within(aboutB).queryByText("Tokens")).toBeNull();
  expect(within(aboutB).queryByText("Folder")).toBeNull();
  expect(within(aboutB).getByText("Started")).toBeTruthy();
  expect(within(details).queryByRole("region", { name: "Files" })).toBeNull();
  expect(within(details).queryByRole("region", { name: "Tickets" })).toBeNull();

  // Switching back to Main Chat restores main Chat sections.
  fireEvent.click(within(details).getByRole("button", { name: /^Main Chat/ }));
  expect(within(details).getByRole("region", { name: "Plan" })).toBeTruthy();
  expect(within(details).getByRole("region", { name: "Context" })).toBeTruthy();
  expect(within(details).getByText("main-only.ts")).toBeTruthy();
});

test("a sub-agent whose counts are still loading shows neither 0 steps nor collapses its detail line", async () => {
  const fixture = subAgentFixtures().finished;
  const uncounted: MockChat = {
    ...fixture,
    chat: {
      ...fixture.chat,
      sub_agents: fixture.chat.sub_agents.map((agent) => {
        if (agent.id !== DEMO.bypass.id) return agent;
        const copy = { ...agent };
        delete copy.steps_count;
        delete copy.files_changed;
        delete copy.result;
        return copy;
      }),
    },
  };
  await open(uncounted);
  expandFoldedTurn();
  const bypassRow = row(/^Sub-agent Find limiter bypasses, finished/);
  // The detail line keeps its place with a non-breaking space and never says "0 steps".
  const detail = bypassRow.querySelector(".chat-subagent-detail");
  expect(detail?.textContent).toBe("\u00a0");
  expect(bypassRow.textContent).not.toMatch(/0 steps|undefined/);

  // Opening the sub-agent view and Details shows neither "0 steps" nor "undefined".
  fireEvent.click(bypassRow);
  await screen.findByRole("heading", { name: "Find limiter bypasses" });
  const details = await openSubAgentDetails();
  const about = within(details).getByRole("region", {
    name: "About this sub-agent",
  });
  expect(within(about).queryByText("Steps")).toBeNull();
  expect(about.textContent).not.toMatch(/0 steps|undefined/i);
});
