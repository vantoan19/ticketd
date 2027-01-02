// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import {
  ChatClientContext,
  unavailableChatClient,
} from "@/features/chats/client";
import { Today } from "./Today";
import { TestReads } from "@/lib/workspace-reads/testing";
import {
  InboxAttentionContext,
  type Attention,
} from "@/features/tickets/use-inbox-attention";
import { inboxClient, type Entry } from "@/lib/api/inbox";
import { BridgeFailure } from "@/lib/api/bridge-failure";
import { client, type Ticket } from "@/lib/api/client";
import { attachments } from "@/lib/api/attachments";
import { automationsClient } from "@/features/automations/client";
import {
  AutomationNavigation,
  RunNavigation,
} from "@/features/automations/navigation";
import { ArtifactPageNavigation } from "@/features/artifacts/chat/artifact-open";
import { designQuestions } from "@/lib/api/design-questions";
beforeEach(() => {
  vi.resetAllMocks();
  bridge.choices.mockResolvedValue({ items: [], has_more: false });
});
afterEach(cleanup);

const bridge = vi.hoisted(() => ({
  list: vi.fn(),
  give: vi.fn(),
  giveStatus: vi.fn(),
  write: vi.fn(),
  upcoming: vi.fn(),
  past: vi.fn(),
  choices: vi.fn<typeof import("@/lib/api/today").todayClient.choices>(),
}));

vi.mock("@/lib/api/today", () => ({ todayClient: bridge }));

test("keeps failed add input focused and reveals a new to-do in a folded list", async () => {
  const row = (id: string, words: string) => ({
    todo: {
      id,
      target: { type: "text", words },
      bucket: { date: "2026-12-29" },
      origin: { actor: null },
      note: null,
    },
    source: { title: words },
    tick: null,
  });
  const day = "2026-12-29";
  const rows = Array.from({ length: 8 }, (_, i) =>
    row(String(i), `Existing ${i}`),
  );
  bridge.list.mockResolvedValue({ day, rows });
  bridge.write.mockRejectedValueOnce(new Error("Disk full"));
  render(<Today />, { wrapper: TestReads });
  const field = await screen.findByRole("textbox", { name: "Add a to-do" });
  expect(screen.queryByRole("button", { name: "Existing 7" })).toBeNull();
  expect(
    screen.queryByRole("button", { name: /Give Existing 0 to an agent/ }),
  ).toBeNull();
  field.focus();
  fireEvent.change(field, { target: { value: "Call the printer" } });
  await act(async () => fireEvent.submit(field.closest("form")!));
  expect(screen.getByRole("alert").textContent).toContain("save the to-do");
  expect((field as HTMLInputElement).value).toBe("Call the printer");
  expect(document.activeElement).toBe(field);

  bridge.write.mockResolvedValueOnce(undefined);
  bridge.list.mockResolvedValue({
    day,
    rows: [...rows, row("8", "Call the printer")],
  });
  await act(async () => fireEvent.submit(field.closest("form")!));
  expect(screen.getByRole("button", { name: "Call the printer" })).toBeTruthy();
  expect(screen.getByRole("status").textContent).toContain("Call the printer");
  expect(document.activeElement).toBe(field);
  expect(bridge.write.mock.calls[0]?.[1]).toBe(bridge.write.mock.calls[1]?.[1]);
});

test("undo sends the original write ID and restores the deleted row", async () => {
  bridge.list.mockResolvedValue({
    day: "2026-12-29",
    rows: [
      {
        todo: {
          id: "a",
          target: { type: "text", words: "Call the printer" },
          bucket: { date: "2026-12-29" },
          origin: { actor: null },
          note: "Ask for Ava",
        },
        source: { title: "Call the printer" },
        tick: null,
      },
    ],
  });
  const original = await bridge.list();
  bridge.write.mockImplementation(async (action) => {
    bridge.list.mockResolvedValue(
      action.operation === "remove" ? { ...original, rows: [] } : original,
    );
  });
  render(<Today />, { wrapper: TestReads });
  fireEvent.click(
    await screen.findByRole("button", { name: "Call the printer" }),
  );
  await act(async () =>
    fireEvent.click(
      screen.getByRole("button", { name: "Delete Call the printer" }),
    ),
  );
  await waitFor(() =>
    expect(
      screen.queryByRole("button", { name: "Call the printer" }),
    ).toBeNull(),
  );
  const removed = bridge.write.mock.calls.at(-1)?.[1];
  await act(async () =>
    fireEvent.keyDown(screen.getByRole("button", { name: "Undo" }), {
      key: "z",
      ctrlKey: true,
    }),
  );
  expect(bridge.write.mock.calls.at(-1)?.[0]).toEqual({
    operation: "undo",
    request_id: removed,
  });
  expect(
    await screen.findByRole("button", { name: "Call the printer" }),
  ).toBeTruthy();
});

test("opening a picture-free review shows its evidence and marks it read until resolved", async () => {
  const marks = vi.spyOn(inboxClient, "setRead").mockResolvedValue(undefined);
  const files = vi.spyOn(attachments, "forTicket").mockResolvedValue([]);
  const evidence = vi.spyOn(client, "evidence");
  try {
    const day = new Date().toISOString().slice(0, 10);
    bridge.list.mockResolvedValue({ day, rows: [] });
    const timestamp = new Date().toISOString();
    evidence.mockResolvedValue([
      {
        id: "receipt-evidence",
        kind: "verification",
        name: "Dispatch receipt checked",
        value: "Passed",
        editing_agent: "Codex",
        created_at: timestamp,
        updated_at: timestamp,
      },
      {
        id: "other-evidence",
        kind: "verification",
        name: "Someone else's proof",
        value: "Passed",
        editing_agent: "Another agent",
        created_at: timestamp,
        updated_at: timestamp,
      },
    ]);
    const entry: Entry = {
      id: 81,
      reference: "T-AB1",
      title: "Look at the new receipt",
      kind: "status",
      to_value: "In review",
      from_value: "In progress",
      timestamp,
      read: false,
      editing_agent: "Codex",
      review_cycle: {
        id: "review",
        plan_id: null,
        plan_name: null,
        started_at: null,
        deferred_until: null,
      },
    };
    const attention: Attention = {
      entries: [entry],
      reviewHistoryNumbers: new Map([[entry.reference, 7]]),
      statuses: new Map(),
      reminders: new Map(),
      latestStatusChanges: new Map(),
      loading: false,
      needsCount: 1,
      waitingChats: [],
      chats: [],
      error: null,
      reload: vi.fn(),
    };
    const content = (value: Attention) => (
      <InboxAttentionContext value={value}>
        <Today />
      </InboxAttentionContext>
    );
    const { rerender } = render(content(attention), { wrapper: TestReads });
    const review = await screen.findByRole("button", {
      name: "Review Look at the new receipt",
    });
    expect(
      screen.getByRole("heading", { name: "1 thing needs you" }),
    ).toBeTruthy();
    expect(evidence).not.toHaveBeenCalled();
    fireEvent.click(review);
    await waitFor(() => expect(marks).toHaveBeenCalledWith([81], true));
    const card = screen.getByRole("region", { name: entry.title });
    expect(
      await within(card).findByText("Dispatch receipt checked"),
    ).toBeTruthy();
    expect(within(card).getByText("Passed")).toBeTruthy();
    expect(within(card).queryByText("Someone else's proof")).toBeNull();
    expect(evidence).toHaveBeenCalledWith(entry.reference, 0);
    rerender(content({ ...attention, entries: [], needsCount: 0 }));
    expect(
      screen.queryByRole("button", { name: "Look at the new receipt" }),
    ).toBeNull();
    expect(screen.getByText("It was dealt with somewhere else.")).toBeTruthy();
  } finally {
    marks.mockRestore();
    files.mockRestore();
    evidence.mockRestore();
  }
});

test("a grouped review keeps a ticket's failure after Move all from the context menu", async () => {
  const timestamp = new Date().toISOString();
  bridge.list.mockResolvedValue({ day: timestamp.slice(0, 10), rows: [] });
  const entries: Entry[] = ["Print receipt", "Check delivery"].map(
    (title, index) => ({
      id: index + 1,
      reference: `T-AB${index + 1}`,
      title,
      kind: "status",
      to_value: "In review",
      from_value: "In progress",
      timestamp,
      read: true,
      editing_agent: "Codex",
      review_cycle: {
        id: `review-${index + 1}`,
        plan_id: "plan-1",
        plan_name: "Send sample parcel",
        started_at: timestamp,
        deferred_until: null,
      },
    }),
  );
  const tickets = entries.map(({ id, reference, title }): Ticket => ({
    id: String(id),
    reference,
    title,
    status: "In review",
    trashed: false,
    body: "",
    project_id: null,
    plan_id: "plan-1",
    availability: null,
    tags: [],
    parent: null,
    children: [],
    prerequisites: [],
  }));
  const show = vi
    .spyOn(client, "showTicket")
    .mockImplementation(async (ref) =>
      tickets.find(({ reference }) => reference === ref)!,
    );
  const change = vi
    .spyOn(client, "changeTicket")
    .mockResolvedValueOnce({ ...tickets[0]!, status: "Done" })
    .mockRejectedValueOnce(
      new BridgeFailure("conflict", "The review changed."),
    );
  try {
    const attention: Attention = {
      entries,
      statuses: new Map(),
      reminders: new Map(),
      latestStatusChanges: new Map(),
      loading: false,
      needsCount: 1,
      waitingChats: [],
      chats: [],
      error: null,
      reload: vi.fn(),
      reviewHistoryNumbers: new Map([
        ["T-AB1", 11],
        ["T-AB2", 12],
      ]),
    };
    const content = (value: Attention) => (
      <InboxAttentionContext value={value}>
        <Today />
      </InboxAttentionContext>
    );
    const { rerender } = render(content(attention), { wrapper: TestReads });
    fireEvent.contextMenu(
      await screen.findByRole("button", {
        name: "Review Send sample parcel",
      }),
    );
    fireEvent.click(
      screen.getByRole("menuitem", { name: "Move all 2 to Done" }),
    );
    expect(screen.queryByRole("menu")).toBeNull();
    await screen.findByRole("button", { name: "Undo" });

    rerender(content({ ...attention, entries: [entries[1]!] }));
    expect(
      screen.queryByRole("button", { name: "Review Print receipt" }),
    ).toBeNull();
    expect(
      within(screen.getByRole("list", { name: "What needs you" })).getByRole(
        "alert",
      ).textContent,
    ).toContain("It changed elsewhere since it was loaded.");
    fireEvent.click(
      screen.getByRole("button", { name: "Review Check delivery" }),
    );
    const remaining = screen.getByRole("region", { name: "Check delivery" });
    expect(within(remaining).getByRole("alert").textContent).toContain(
      "It changed elsewhere since it was loaded.",
    );
  } finally {
    show.mockRestore();
    change.mockRestore();
  }
});

function showFailedRun(
  problems: import("@/features/automations/client").Automation["problems"],
) {
  const timestamp = new Date().toISOString();
  bridge.list.mockResolvedValue({ day: timestamp.slice(0, 10), rows: [] });
  const entry: Entry = {
    id: 21,
    reference: "",
    title: "Prepare shipping labels",
    kind: "automation_run",
    to_value: "The agent reached its limit.",
    from_value: "run-1",
    timestamp,
    read: true,
    editing_agent: null,
    run_needs_you: true,
  };
  const definition = {
    name: entry.title,
    trigger: { kind: "by_hand" as const },
    conditions: [],
    steps: [],
  };
  const run: Awaited<ReturnType<typeof automationsClient.run>> = {
    id: "run-1",
    automation_id: "automation-1",
    status: "needs_attention",
    reason: entry.to_value,
    needs_you: true,
    answer: null,
    automation_deleted: false,
    ticket: null,
    created_at: timestamp,
    started_at: timestamp,
    ended_at: timestamp,
    definition,
    steps: [],
  };
  const readRun = vi.spyOn(automationsClient, "run").mockResolvedValue(run);
  const readAutomations = vi
    .spyOn(automationsClient, "automations")
    .mockResolvedValue([
      {
        ...definition,
        id: "automation-1",
        enabled: false,
        arrived_off: false,
        has_ticket: false,
        problems,
      },
    ]);
  const open = vi.fn();
  const attention: Attention = {
    entries: [entry],
    statuses: new Map(),
    reminders: new Map(),
    latestStatusChanges: new Map(),
    loading: false,
    needsCount: 1,
    waitingChats: [],
    chats: [],
    error: null,
    reload: vi.fn(),
  };
  render(
    <AutomationNavigation value={open}>
      <RunNavigation value={vi.fn()}>
        <InboxAttentionContext value={attention}>
          <Today />
        </InboxAttentionContext>
      </RunNavigation>
    </AutomationNavigation>,
    { wrapper: TestReads },
  );
  return {
    run,
    open,
    reload: attention.reload,
    restore() {
      readRun.mockRestore();
      readAutomations.mockRestore();
    },
  };
}

test("a failed run's context menu opens its incomplete Automation instead of running it again", async () => {
  const { open, restore } = showFailedRun([
    { step_id: null, message: "Add a step" },
  ]);
  try {
    const row = await screen.findByRole("button", {
      name: "Open Prepare shipping labels",
    });
    fireEvent.click(row);
    expect(
      await screen.findByRole("button", { name: "Open Automation" }),
    ).toBeTruthy();
    fireEvent.contextMenu(
      screen.getByRole("button", { name: "Close Prepare shipping labels" }),
    );
    const menu = screen.getByRole("menu", {
      name: "Prepare shipping labels actions",
    });
    expect(
      within(menu).getByRole("menuitem", { name: "Open run" }),
    ).toBeTruthy();
    expect(
      within(menu).queryByRole("menuitem", { name: "Run again" }),
    ).toBeNull();
    fireEvent.click(
      within(menu).getByRole("menuitem", { name: "Open Automation" }),
    );
    expect(open).toHaveBeenCalledWith("automation-1");
  } finally {
    restore();
  }
});

test("Today reviews Connector effects before running an Automation again", async () => {
  const { run, reload, restore } = showFailedRun([]);
  const effect = {
    id: "receipt-1",
    connector: "mail",
    tool: "send_email",
    target: "Shipping labels",
    link: null,
    confirmed: true,
  };
  const runAgain = vi
    .spyOn(automationsClient, "runAgain")
    .mockResolvedValueOnce({ connector_effects: [effect] })
    .mockResolvedValueOnce({ ...run, id: "run-2", status: "queued" });
  try {
    fireEvent.click(
      await screen.findByRole("button", {
        name: "Open Prepare shipping labels",
      }),
    );
    const action = await screen.findByRole("button", { name: "Run again" });
    vi.useFakeTimers();
    fireEvent.click(action);
    expect(runAgain).not.toHaveBeenCalled();
    await act(async () => vi.advanceTimersByTimeAsync(5_000));
    const review = screen.getByRole("dialog", {
      name: "Run “Prepare shipping labels” again?",
    });
    expect(within(review).getByText("Shipping labels")).toBeTruthy();
    expect(runAgain).toHaveBeenCalledExactlyOnceWith(
      "run-1",
      expect.any(String),
      undefined,
      true,
    );
    expect(reload).not.toHaveBeenCalled();

    await act(async () =>
      fireEvent.click(
        within(review).getByRole("button", { name: "Run again" }),
      ),
    );
    expect(runAgain).toHaveBeenLastCalledWith(
      "run-1",
      expect.any(String),
      [effect],
      true,
    );
    expect(reload).toHaveBeenCalledOnce();
  } finally {
    vi.useRealTimers();
    runAgain.mockRestore();
    restore();
  }
});

test("keeps missing record titles visible and removes the unavailable source action", async () => {
  const day = "2026-12-29";
  const rows = [
    {
      kind: "ticket",
      title: "Order test prints in Kochi",
      reference: "T-ST20",
    },
    { kind: "chat", title: "Room preview", reference: null },
  ].map(({ kind, title, reference }) => ({
    todo: {
      id: kind,
      target: { type: "record", kind, id: kind },
      bucket: { date: day },
      origin: { actor: null, device_label: "the studio Mac" },
      note: null,
    },
    source: { title, reference, missing: true, trashed: false, status: null },
    tick: null,
  }));
  bridge.list.mockResolvedValue({ day, rows });
  const openTicket = vi.fn();
  render(<Today onOpenTicket={openTicket} />, { wrapper: TestReads });

  const ticket = await screen.findByRole("button", {
    name: "Order test prints in Kochi",
    description: "Hasn’t arrived from the studio Mac yet",
  });
  expect(
    screen.getByRole("button", {
      name: "Room preview",
      description: "This Chat is on the studio Mac",
    }),
  ).toBeTruthy();
  fireEvent.click(ticket);
  expect(screen.queryByRole("button", { name: /Open ticket for/ })).toBeNull();
  expect(openTicket).not.toHaveBeenCalled();
});

test("shows five choices and then ten more and leaves Choose tickets open after adding", async () => {
  const choices = Array.from({ length: 15 }, (_, number) => ({
    target: {
      type: "record" as const,
      kind: "ticket" as const,
      id: String(number),
    },
    title: `Candidate ${number}`,
    reference: `T-${number}`,
    reason: "Ready",
  }));
  bridge.list.mockResolvedValue({ day: "2026-12-29", rows: [] });
  bridge.choices.mockImplementation(
    async (_query, _ticketsOnly, offset, limit) => ({
      items: choices.slice(offset, offset + limit),
      has_more: offset + limit < choices.length,
    }),
  );
  const openTicket = vi.fn();
  renderTodayGiving(openTicket);
  const list = await screen.findByRole("list", { name: "Available tickets" });
  expect(list.children).toHaveLength(5);
  fireEvent.contextMenu(
    within(list).getByRole("button", { name: "Candidate 0" }),
  );
  const choiceMenu = screen.getByRole("menu", { name: "Candidate 0 actions" });
  expect(
    within(choiceMenu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent),
  ).toEqual([
    "Open ticket",
    "Add to your to-dos",
    "Give to agent",
    "Another day",
    "Copy reference",
    "Copy Markdown link",
  ]);
  fireEvent.click(
    within(choiceMenu).getByRole("menuitem", { name: "Open ticket" }),
  );
  expect(openTicket).toHaveBeenCalledWith("T-0");
  fireEvent.contextMenu(
    within(list).getByRole("button", { name: "Candidate 1" }),
  );
  fireEvent.click(screen.getByRole("menuitem", { name: "Another day" }));
  await act(async () =>
    fireEvent.change(screen.getByLabelText("Pick a date"), {
      target: { value: "2027-01-22" },
    }),
  );
  expect(bridge.write).toHaveBeenCalledWith(
    {
      operation: "add",
      target: choices[1]?.target,
      day: { date: "2027-01-22" },
    },
    expect.any(String),
  );
  bridge.choices.mockClear();
  fireEvent.click(screen.getByRole("button", { name: "Show more" }));
  await waitFor(() =>
    expect(
      screen.getByRole("list", { name: "Available tickets" }).children,
    ).toHaveLength(15),
  );
  expect(bridge.choices.mock.calls).toEqual([[null, true, 4, 11]]);
  await act(async () =>
    fireEvent.click(screen.getByRole("button", { name: "Add Candidate 0" })),
  );
  expect(bridge.write).toHaveBeenCalledWith(
    {
      operation: "add",
      target: choices[0]?.target,
      day: { date: "2026-12-29" },
    },
    expect.any(String),
  );
  expect(screen.getByRole("list", { name: "Available tickets" })).toBeTruthy();
});

test.each(["new leader", "same boundary"] as const)(
  "reconciles the chooser when ticket eligibility changes (%s)",
  async (scenario) => {
    const choices = Array.from({ length: 16 }, (_, number) => ({
      target: {
        type: "record" as const,
        kind: "ticket" as const,
        id: String(number),
      },
      title: `Candidate ${number}`,
      reference: `T-${number}`,
      reason: "Ready",
    }));
    let eligible =
      scenario === "new leader"
        ? choices.slice(1)
        : [choices[5]!, ...choices.slice(1, 5), ...choices.slice(6)];
    bridge.list.mockResolvedValue({ day: "2026-12-29", rows: [] });
    bridge.choices.mockImplementation(
      async (_query, _ticketsOnly, offset, limit) => ({
        items: eligible.slice(offset, offset + limit),
        has_more: offset + limit < eligible.length,
      }),
    );
    renderTodayGiving(vi.fn());
    const list = await screen.findByRole("list", { name: "Available tickets" });
    expect(list.children).toHaveLength(5);
    eligible = choices;
    fireEvent.click(screen.getByRole("button", { name: "Show more" }));
    await within(list).findByRole("button", { name: "Candidate 0" });
    expect(
      Array.from(
        list.querySelectorAll("[data-today-choice]"),
        (row) => row.textContent,
      ),
    ).toEqual(
      choices.slice(0, 15).map(({ title }) => expect.stringContaining(title)),
    );
  },
);

async function giveMenuForPrinter() {
  bridge.list.mockResolvedValue({
    day: "2026-12-29",
    rows: [
      {
        todo: {
          id: "print",
          target: { type: "text", words: "Call the printer" },
          bucket: { date: "2026-12-29" },
          origin: { actor: null },
          note: "Ask for Ava",
        },
        source: { title: "Call the printer" },
        tick: null,
      },
    ],
  });
  renderTodayGiving();
  const give = await screen.findByRole("button", {
    name: "Give Call the printer to an agent",
  });
  fireEvent.keyDown(give, { key: "Enter" });
  return await screen.findByRole("menuitem", { name: "Codex" });
}

test("a written to-do can be given away and undone before it reaches the Chat host", async () => {
  fireEvent.click(await giveMenuForPrinter());
  expect(screen.getByText("Starting Codex…")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  expect(screen.queryByText("Starting Codex…")).toBeNull();
  expect(bridge.give).not.toHaveBeenCalled();
});

test("a failed dispatch keeps the to-do and retry repeats the same request", async () => {
  bridge.give
    .mockRejectedValueOnce(new Error("Codex needs a connection."))
    .mockResolvedValueOnce({ chat_id: "one-chat", row: "print", notice: null });
  bridge.giveStatus.mockResolvedValue({ state: "started" });
  const choose = await giveMenuForPrinter();
  vi.useFakeTimers();
  try {
    fireEvent.click(choose);
    await act(async () => vi.advanceTimersByTimeAsync(4_999));
    expect(bridge.give).not.toHaveBeenCalled();
    await act(async () => vi.advanceTimersByTimeAsync(1));
    expect(screen.getByRole("alert").textContent).toContain("couldn’t start");
    expect(
      screen.getByRole("button", { name: "Call the printer" }),
    ).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await act(async () => vi.advanceTimersByTimeAsync(5_500));
    expect(bridge.give).toHaveBeenCalledTimes(2);
    expect(bridge.give.mock.calls[0]?.[0]).toEqual(
      bridge.give.mock.calls[1]?.[0],
    );
    expect(screen.queryByRole("alert")).toBeNull();
  } finally {
    vi.useRealTimers();
  }
});

test("the to-do stays available when starting an agent offline", async () => {
  const choose = await giveMenuForPrinter();
  const online = vi.spyOn(navigator, "onLine", "get").mockReturnValue(false);
  vi.useFakeTimers();
  try {
    fireEvent.click(choose);
    await act(async () => vi.advanceTimersByTimeAsync(5_000));
    expect(screen.getByRole("alert").textContent).toContain("You’re offline.");
    expect(
      screen.getByRole("button", { name: "Call the printer" }),
    ).toBeTruthy();
    expect(bridge.give).not.toHaveBeenCalled();
  } finally {
    online.mockRestore();
    vi.useRealTimers();
  }
});

function renderTodayGiving(onOpenTicket?: (reference: string) => void) {
  const chat = new Proxy(unavailableChatClient, {
    get(client, property, receiver) {
      if (property === "harnesses")
        return async () => [{ id: "codex", name: "Codex" }];
      return Reflect.get(client, property, receiver);
    },
  });
  return render(
    <ChatClientContext.Provider value={chat}>
      <Today {...(onOpenTicket && { onOpenTicket })} />
    </ChatClientContext.Provider>,
    { wrapper: TestReads },
  );
}

test("an exact mention gives away the text while an unknown name stays in the to-do", async () => {
  const day = "2026-12-29";
  bridge.list.mockResolvedValue({ day, rows: [] });
  bridge.write.mockImplementation((action) =>
    Promise.resolve({
      todo: { id: "new", target: action.target },
    }),
  );
  renderTodayGiving();
  const field = await screen.findByRole("textbox", { name: "Add a to-do" });
  fireEvent.change(field, { target: { value: "Print a draft @Codex" } });
  await screen.findByRole("button", { name: "Codex" });
  await act(async () => fireEvent.keyDown(field, { key: "Enter" }));
  expect(bridge.write.mock.calls[0]?.[0]).toMatchObject({
    operation: "add",
    target: { type: "text", words: "Print a draft" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  fireEvent.change(field, { target: { value: "Email @unknown" } });
  await act(async () => fireEvent.keyDown(field, { key: "Enter" }));
  expect(bridge.write.mock.calls[1]?.[0]).toMatchObject({
    target: { type: "text", words: "Email @unknown" },
  });
  expect(bridge.give).not.toHaveBeenCalled();
});

test("keeps the old day while a field is focused and rolls forward on blur", async () => {
  bridge.list.mockResolvedValue({ day: "2026-12-29", rows: [] });
  render(<Today />, { wrapper: TestReads });
  const field = await screen.findByRole("textbox", { name: "Add a to-do" });
  field.focus();
  fireEvent.change(field, { target: { value: "Finish this thought" } });
  bridge.list.mockResolvedValue({ day: "2026-12-30", rows: [] });
  await act(async () => window.dispatchEvent(new Event("focus")));
  expect(screen.getByText("Tuesday")).toBeTruthy();
  expect((field as HTMLTextAreaElement).value).toBe("Finish this thought");
  await act(async () => field.blur());
  expect(await screen.findByText("Wednesday")).toBeTruthy();
});

test("a blocked ticket keeps its Give action disabled", async () => {
  const day = "2026-12-29";
  bridge.list.mockResolvedValue({
    day,
    rows: [
      {
        todo: {
          id: "blocked",
          target: { type: "record", kind: "ticket", id: "ticket-id" },
          bucket: { date: day },
          origin: { actor: null },
          note: null,
        },
        source: {
          title: "Check the proof",
          reference: "T-PF1",
          status: "Todo",
          blocked: true,
        },
        tick: null,
      },
    ],
  });
  renderTodayGiving();
  const give = await screen.findByRole<HTMLButtonElement>("button", {
    name: "Give Check the proof to an agent",
  });
  expect(give.disabled).toBe(true);
  expect(bridge.give).not.toHaveBeenCalled();
});

test("Upcoming offers Give and keeps the date until the Chat starts", async () => {
  const day = "2026-12-29";
  const bucket = { date: "2026-12-30" };
  bridge.list.mockResolvedValue({ day, rows: [] });
  bridge.upcoming.mockResolvedValue([
    {
      bucket,
      runs: [],
      rows: [
        {
          todo: {
            id: "print",
            target: { type: "text", words: "Call the printer" },
            bucket,
            origin: { actor: null },
            note: null,
          },
          source: { title: "Call the printer" },
          tick: null,
        },
      ],
    },
  ]);
  bridge.give.mockResolvedValue({
    chat_id: "new-chat",
    row: "print",
    notice: null,
  });
  bridge.giveStatus.mockResolvedValue({ state: "starting" });
  renderTodayGiving();
  fireEvent.click(screen.getByRole("tab", { name: "Upcoming" }));
  const give = await screen.findByRole("button", {
    name: "Give Call the printer to an agent",
  });
  fireEvent.keyDown(give, { key: "Enter" });
  const codex = await screen.findByRole("menuitem", { name: "Codex" });
  vi.useFakeTimers();
  try {
    fireEvent.click(codex);
    await act(async () => vi.advanceTimersByTimeAsync(5_500));
    expect(bridge.give).toHaveBeenCalledWith(
      expect.objectContaining({ row: "print" }),
    );
    expect(
      screen.getByRole("button", { name: "Call the printer" }),
    ).toBeTruthy();
    expect(bridge.write).not.toHaveBeenCalled();
    bridge.upcoming.mockResolvedValue([{ bucket, runs: [], rows: [] }]);
    bridge.giveStatus.mockResolvedValue({ state: "started" });
    await act(async () => vi.advanceTimersByTimeAsync(1_000));
    expect(
      screen.queryByRole("button", { name: "Call the printer" }),
    ).toBeNull();
  } finally {
    vi.useRealTimers();
  }
});

test("edits an opened text row in place and keeps the draft after a failed Enter", async () => {
  const day = "2026-12-29";
  bridge.list.mockResolvedValue({
    day,
    rows: [
      {
        todo: {
          id: "print",
          target: { type: "text", words: "Call the printer" },
          bucket: { date: day },
          origin: { actor: null },
          note: null,
        },
        source: { title: "Call the printer" },
        tick: null,
      },
    ],
  });
  bridge.write.mockRejectedValueOnce(new Error("Disk full"));
  render(<Today />, { wrapper: TestReads });
  fireEvent.click(
    await screen.findByRole("button", { name: "Call the printer" }),
  );
  const title = screen.getByRole<HTMLTextAreaElement>("textbox", {
    name: "Edit Call the printer",
  });
  expect(title).toBe(document.activeElement);
  expect(title.rows).toBe(1);
  expect(screen.queryByRole("button", { name: "Call the printer" })).toBeNull();
  expect(
    screen.queryByRole("button", { name: "Save Call the printer" }),
  ).toBeNull();
  fireEvent.change(title, { target: { value: "Call the designer" } });
  expect(
    screen.getByRole("button", { name: "Save Call the printer" }),
  ).toBeTruthy();
  await act(async () => fireEvent.keyDown(title, { key: "Enter" }));
  expect(bridge.write.mock.calls[0]?.[0]).toMatchObject({
    operation: "change",
    row: "print",
    words: "Call the designer",
  });
  expect(title.value).toBe("Call the designer");
  expect(title).toBe(document.activeElement);
  fireEvent.keyDown(title, { key: "Escape" });
  const restored = await screen.findByRole("button", {
    name: "Call the printer",
  });
  await waitFor(() => expect(document.activeElement).toBe(restored));
});

test("Upcoming puts a selected date on a new to-do", async () => {
  bridge.list.mockResolvedValue({ day: "2026-12-29", rows: [] });
  bridge.upcoming.mockResolvedValue([
    { bucket: { date: "2026-12-30" }, rows: [], runs: [] },
  ]);
  bridge.write.mockResolvedValue(undefined);
  render(<Today />, { wrapper: TestReads });
  fireEvent.click(screen.getByRole("tab", { name: "Upcoming" }));
  expect(await screen.findByRole("heading", { name: "Tomorrow" })).toBeTruthy();
  const field = screen.getByRole("textbox", { name: "Add a to-do" });
  fireEvent.change(field, { target: { value: "Call the printer tomorrow" } });
  await act(async () => fireEvent.submit(field.closest("form")!));
  expect(bridge.write.mock.calls[0]?.[0]).toMatchObject({
    operation: "add",
    day: { date: "2026-12-30" },
  });
});

test("Upcoming shows an Automation's start time in the local clock format", async () => {
  bridge.list.mockResolvedValue({ day: "2026-12-29", rows: [] });
  bridge.upcoming.mockResolvedValue([
    {
      bucket: { date: "2026-12-30" },
      rows: [],
      runs: [{ id: "proofs", name: "Publish proofs", time: "15:07:00" }],
    },
  ]);
  render(<Today />, { wrapper: TestReads });
  fireEvent.click(screen.getByRole("tab", { name: "Upcoming" }));
  const startTime = new Intl.DateTimeFormat(undefined, {
    hour: "numeric",
    minute: "2-digit",
  }).format(new Date(2026, 11, 30, 15, 7));
  expect(await screen.findByText(`Starts at ${startTime}`)).toBeTruthy();
});

test("Past opens three completed days and shows seven additional days", async () => {
  const day = "2026-12-29";
  bridge.list.mockResolvedValue({ day, rows: [] });
  const groups = Array.from({ length: 10 }, (_, index) => {
    const title = `Finished ${index + 1}`;
    return {
      day: `2026-12-${28 - index}`,
      rows: [
        {
          todo: {
            id: title,
            target: { type: "text", words: title },
            origin: {},
          },
          source: { title },
        },
      ],
    };
  });
  bridge.past.mockImplementation((_day, offset, limit) =>
    groups.slice(offset, offset + limit),
  );
  render(<Today />, { wrapper: TestReads });
  const today = screen.getByRole("tab", { name: "Today" });
  today.focus();
  fireEvent.keyDown(today, { key: "ArrowLeft" });
  expect(document.activeElement).toBe(
    screen.getByRole("tab", { name: "Past" }),
  );
  expect(
    await screen.findByRole("button", { name: "Finished 3" }),
  ).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Finished 4" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Show 7 more days" }));
  expect(
    await screen.findByRole("button", { name: "Finished 10" }),
  ).toBeTruthy();
});

test("puts delegated and linked work in Working now without duplicate to-dos or remote Chat controls", async () => {
  const day = "2026-12-29";
  const time = "2026-12-29T09:30:00Z";
  const rows = [
    {
      todo: {
        id: "local",
        target: { type: "text", words: "Print samples" },
        bucket: { date: day },
        origin: { actor: null },
      },
      source: { title: "Print samples" },
      tick: null,
    },
    {
      todo: {
        id: "remote",
        target: { type: "text", words: "Check receipts" },
        bucket: { date: day },
        origin: { actor: null },
        delegation: {
          agent_label: "Reviewer",
          device_id: "studio",
          device_label: "Studio Mac",
          since: time,
        },
      },
      source: { title: "Check receipts" },
      tick: null,
    },
  ];
  bridge.list.mockResolvedValue({ day, rows, device_id: "laptop" });
  const running = {
    id: "chat",
    title: "Sample run",
    today_todo_id: "local",
    harness_name: "Codex",
    retention: "active",
    activity: "working",
    needs_you: false,
    muted: false,
    created_at: time,
    updated_at: time,
    tickets: [],
    status: { rank: "working", unseen: false, word: "Working" },
    current_step: "Checking the samples",
  } as const;
  const model: Attention = {
    chats: [{ ...running, tickets: [] }],
    waitingChats: [],
    entries: [],
    loading: false,
    error: null,
    needsCount: 0,
    statuses: new Map(),
    reminders: new Map(),
    latestStatusChanges: new Map(),
    reload() {},
  };
  render(
    <InboxAttentionContext value={model}>
      <Today />
    </InboxAttentionContext>,
    { wrapper: TestReads },
  );
  expect(await screen.findByText("Nothing to do right now")).toBeTruthy();
  const working = within(screen.getByRole("list", { name: "Working now" }));
  expect(working.getByRole("button", { name: "Print samples" })).toBeTruthy();
  expect(working.getByText("Check receipts")).toBeTruthy();
  expect(working.getByText(/Reviewer.*Studio Mac/)).toBeTruthy();
  expect(working.getAllByRole("button", { name: /^Stop/ })).toHaveLength(1);
  expect(
    within(screen.getByRole("list", { name: "To-dos" })).queryAllByRole(
      "listitem",
    ),
  ).toHaveLength(0);
});

test("counts an explicitly unticked ticket once even after the ticket moves to Done", async () => {
  const day = "2026-12-29";
  const ticket = { title: "Print labels", reference: "T-AB42" };
  bridge.list.mockResolvedValue({
    day,
    rows: [
      {
        todo: {
          id: "todo",
          target: { type: "record", kind: "ticket", id: "ticket" },
          bucket: { date: day },
          origin: { actor: null },
          note: null,
        },
        source: { ...ticket, status: "Done" },
        tick: null,
      },
    ],
    completed_tickets: [ticket, { title: "Post samples", reference: "T-AB43" }],
  });
  render(<Today />, { wrapper: TestReads });
  expect(await screen.findByText("1 to-do left")).toBeTruthy();
  expect(screen.getByText(/1 of 2 done/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Done 1" }));
  expect(
    screen.getByRole("checkbox", { name: "Tick Print labels" }),
  ).toBeTruthy();
  const done = within(screen.getByRole("list", { name: "Done" }));
  expect(done.queryByText("Print labels")).toBeNull();
  expect(done.getByText("Post samples")).toBeTruthy();
});

test("counts and opens an unlisted ticket completed today", async () => {
  bridge.list.mockResolvedValue({
    day: "2026-12-29",
    rows: [],
    completed_tickets: [{ reference: "T-AB42", title: "Print labels" }],
  });
  const open = vi.fn();
  render(<Today onOpenTicket={open} />, { wrapper: TestReads });
  expect(await screen.findByText("All done for today")).toBeTruthy();
  expect(screen.getByText(/1 of 1 done/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Done 1" }));
  fireEvent.click(screen.getByRole("button", { name: "Print labels" }));
  expect(open).toHaveBeenCalledWith("T-AB42");
});

test("keeps focus on a working Chat when another Chat is added ahead of it", async () => {
  const day = "2026-12-29";
  const recent = "2026-12-29T09:30:00Z";
  bridge.list.mockResolvedValue({ day, rows: [] });
  const first = {
    id: "first",
    title: "Print labels",
    harness_name: "Codex",
    retention: "active",
    activity: "working",
    needs_you: false,
    muted: false,
    created_at: recent,
    updated_at: recent,
    tickets: [{ reference: "T-AB42", status: "In progress" }],
    status: { rank: "working", unseen: false, word: "Working" },
  } as const;
  const model: Attention = {
    chats: [{ ...first, tickets: [...first.tickets] }],
    waitingChats: [],
    entries: [],
    loading: false,
    error: null,
    needsCount: 0,
    statuses: new Map(),
    reminders: new Map(),
    latestStatusChanges: new Map(),
    reload() {},
  };
  const widget = (value: Attention) => (
    <InboxAttentionContext value={value}>
      <Today />
    </InboxAttentionContext>
  );
  const view = render(widget(model), { wrapper: TestReads });
  const working = within(
    await screen.findByRole("list", { name: "Working now" }),
  );
  const selected = working.getByRole("button", { name: "Print labels" });
  act(() => selected.focus());
  view.rerender(
    widget({
      ...model,
      chats: [
        ...model.chats,
        {
          ...first,
          id: "next",
          title: "Check output",
          harness_name: "Claude Code",
          created_at: "2026-12-29T09:35:00Z",
          tickets: [...first.tickets],
        },
      ],
    }),
  );
  expect(working.getAllByRole("listitem")).toHaveLength(2);
  expect(working.getByRole("button", { name: "Check output" })).toBeTruthy();
  expect(document.activeElement).toBe(selected);
  expect(working.getAllByRole("listitem")[0]?.contains(selected)).toBe(true);
});

test("shows the answer after live reopening even while Today still has the automatic tick", async () => {
  const day = "2026-12-29";
  const recent = new Date().toISOString();
  bridge.list.mockResolvedValue({
    day,
    rows: [
      {
        todo: {
          id: "todo",
          target: { type: "record", kind: "ticket", id: "ticket" },
          bucket: { date: day },
          origin: { actor: null },
          note: null,
        },
        source: { title: "Print labels", reference: "T-AB42", status: "Done" },
        tick: { day, done: true, automatic: true },
      },
    ],
  });
  const model: Attention = {
    chats: [
      {
        id: "answer",
        title: "Print labels",
        harness_name: "Codex",
        retention: "active",
        activity: "waiting",
        needs_you: false,
        muted: false,
        created_at: recent,
        updated_at: recent,
        tickets: [{ reference: "T-AB42", status: "Done" }],
        status: { rank: "idle", unseen: false, word: "Idle" },
        today_todo_id: "todo",
        today_answer: {
          turn: "turn",
          ended_at: recent,
          background_failed: false,
        },
      },
    ],
    closedChatTickets: new Set(["T-AB42"]),
    closedTodayTodos: new Set(["todo"]),
    waitingChats: [],
    entries: [],
    loading: false,
    error: null,
    needsCount: 0,
    statuses: new Map(),
    reminders: new Map(),
    latestStatusChanges: new Map(),
    reload() {},
  };
  const widget = (value: Attention) => (
    <InboxAttentionContext value={value}>
      <Today />
    </InboxAttentionContext>
  );
  const view = render(widget(model), { wrapper: TestReads });
  await screen.findByRole("button", { name: "Done 1" });
  expect(screen.queryByRole("list", { name: "What needs you" })).toBeNull();
  view.rerender(
    widget({
      ...model,
      closedChatTickets: new Set(),
      closedTodayTodos: new Set(),
      openTodayTicketTodos: new Set(["todo"]),
    }),
  );
  const needsYou = await screen.findByRole("list", { name: "What needs you" });
  expect(
    within(needsYou).getByRole("button", { name: "Read Print labels" }),
  ).toBeTruthy();
  expect(bridge.list).toHaveBeenCalledTimes(1);
  fireEvent.contextMenu(
    within(needsYou).getByRole("button", { name: "Read Print labels" }),
  );
  const menu = await screen.findByRole("menu");
  expect(
    within(menu).getByRole("menuitem", { name: "Copy reference" }),
  ).toBeTruthy();
  expect(
    within(menu).getByRole("menuitem", { name: "Copy Markdown link" }),
  ).toBeTruthy();
});

test("offers the chooser beside quick add and moves a collapsed to-do directly to tomorrow", async () => {
  const day = "2026-12-29";
  const words = "Call the framer";
  bridge.list.mockResolvedValue({
    day,
    rows: [
      {
        todo: {
          id: "f",
          target: { type: "text", words },
          bucket: { date: day },
          origin: { actor: null },
          note: null,
        },
        source: { title: words },
        tick: null,
      },
    ],
  });
  render(<Today />, { wrapper: TestReads });
  const field = await screen.findByRole("textbox", { name: "Add a to-do" });
  expect(
    within(field.closest("form")!).getByRole("button", {
      name: "Choose tickets",
    }),
  ).toBeTruthy();
  bridge.list.mockResolvedValue({ day, rows: [] });
  await act(async () =>
    fireEvent.click(
      screen.getByRole("button", { name: "Do Call the framer tomorrow" }),
    ),
  );
  expect(bridge.write.mock.calls[0]?.[0]).toEqual({
    operation: "change",
    row: "f",
    day: { date: "2026-12-30" },
  });
  expect(
    await screen.findByRole("heading", { name: "Choose tickets" }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Close" }));
  fireEvent.change(field, { target: { value: "Keep my draft" } });
  fireEvent.change(field, { target: { value: "" } });
  expect(screen.queryByRole("heading", { name: "Choose tickets" })).toBeNull();
  expect(screen.getByRole("button", { name: "Choose tickets" })).toBeTruthy();
});

test("queues a message from a working row after the Undo window", async () => {
  const time = "2026-12-29T09:30:00Z";
  bridge.list.mockResolvedValue({ day: "2026-12-29", rows: [] });
  const running = {
    id: "working-chat",
    title: "Check the receipts",
    today_todo_id: "delegated",
    harness_name: "Codex",
    retention: "active",
    activity: "working",
    needs_you: false,
    muted: false,
    created_at: time,
    updated_at: time,
    tickets: [{ reference: "T-AB42", status: "In progress" }],
    status: { rank: "working", unseen: false, word: "Working" },
  } as const;
  const inbox: Attention = {
    chats: [{ ...running, tickets: [...running.tickets] }],
    waitingChats: [],
    entries: [],
    loading: false,
    error: null,
    needsCount: 0,
    statuses: new Map(),
    reminders: new Map(),
    latestStatusChanges: new Map(),
    reload() {},
  };
  const queue = vi.fn(async () => {});
  const send = vi.fn(async () => {});
  const stop = vi.fn(() => new Promise<void>(() => {}));
  const openTicket = vi.fn();
  render(
    <ChatClientContext
      value={{
        ...unavailableChatClient,
        harnesses: async () => [],
        queue,
        send,
        stop,
      }}
    >
      <InboxAttentionContext value={inbox}>
        <Today onOpenTicket={openTicket} />
      </InboxAttentionContext>
    </ChatClientContext>,
    { wrapper: TestReads },
  );
  const row = await screen.findByRole("button", { name: running.title });
  fireEvent.keyDown(row, { key: "F10", shiftKey: true });
  const menu = screen.getByRole("menu", { name: running.title + " actions" });
  expect(
    within(menu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent),
  ).toEqual([
    "Open ticket",
    "Open Chat",
    "Message Codex",
    "Stop Codex",
    "Copy reference",
    "Copy Markdown link",
  ]);
  fireEvent.click(
    within(menu).getByRole("menuitem", { name: "Message Codex" }),
  );
  const message = screen.getByRole("textbox", { name: "Message Codex" });
  vi.useFakeTimers();
  try {
    fireEvent.change(message, { target: { value: "Check May as well" } });
    fireEvent.click(screen.getByRole("button", { name: "Send message" }));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(4_999);
    });
    expect(queue).not.toHaveBeenCalled();
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Undo" }));
    });
    expect((message as HTMLTextAreaElement).value).toBe("Check May as well");
    fireEvent.click(screen.getByRole("button", { name: "Send message" }));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(5_000);
    });
    expect(queue).toHaveBeenCalledExactlyOnceWith(
      running.id,
      "Check May as well",
    );
    fireEvent.change(message, {
      target: { value: "Use the corrected invoice" },
    });
    fireEvent.keyDown(message, { key: "Enter", ctrlKey: true });
    await act(async () => {});
    expect(send).toHaveBeenCalledExactlyOnceWith(
      running.id,
      "Use the corrected invoice",
    );
    fireEvent.click(
      screen.getByRole("button", { name: "Stop " + running.title }),
    );
    expect(stop).toHaveBeenCalledExactlyOnceWith(running.id);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(10_000);
    });
    expect(screen.getByText(/Hasn’t confirmed that it stopped/)).toBeTruthy();
    expect(
      screen.getAllByRole("button", { name: "Open Chat" }).length,
    ).toBeGreaterThan(0);
  } finally {
    vi.useRealTimers();
  }
});
test("returns an answered delegation from the other computer to the to-do list", async () => {
  bridge.list.mockResolvedValue({
    day: "2026-12-29",
    device_id: "laptop",
    rows: [
      {
        todo: {
          id: "remote",
          target: { type: "text", words: "Check receipts" },
          bucket: { date: "2026-12-29" },
          origin: {},
          delegation: {
            agent_label: "Reviewer",
            device_id: "studio",
            device_label: "Studio Mac",
            since: "2026-12-29T09:30:00Z",
            answered: true,
          },
        },
        source: { title: "Check receipts" },
        tick: null,
      },
    ],
  });
  render(<Today />, { wrapper: TestReads });
  const todos = await screen.findByRole("list", { name: "To-dos" });
  expect(within(todos).getByText("Answer on Studio Mac")).toBeTruthy();
  expect(screen.queryByRole("list", { name: "Working now" })).toBeNull();
});

test("a design question is one row under What needs you, and opens its Design at the pin", async () => {
  bridge.list.mockResolvedValue({ day: "2026-12-29", rows: [] });
  vi.spyOn(designQuestions, "open").mockResolvedValue([
    {
      discussion_id: "q",
      artifact_id: "checkout",
      title: "Checkout",
      question: "Keep the address after a decline?",
      answers: ["Keep it", "Clear it"],
      asked_by: "Claude Code",
      asked_at: "2026-12-29T10:00:00Z",
      open: true,
      pinned: {
        revision_id: "r",
        payload_id: "p",
        filename: "pay.html",
        locator: {
          kind: "design",
          screen: "pay",
          state: null,
          flow: null,
          step: null,
          title: "Payment",
          selector: null,
          words: "",
          control: false,
          x: 9500,
          y: 500,
          width: 0,
          height: 0,
        },
        artifact: { version_id: "v1", member: "pay.html" },
      },
      chat_id: null,
      agent_id: null,
    },
  ]);
  const open = vi.fn();
  render(
    <ArtifactPageNavigation value={open}>
      <Today />
    </ArtifactPageNavigation>,
    { wrapper: TestReads },
  );

  const list = await screen.findByRole("list", { name: "What needs you" });
  expect(within(list).getByText("Claude Code asks · Checkout")).toBeTruthy();
  fireEvent.click(
    within(list).getByRole("button", {
      name: "Answer Keep the address after a decline?",
    }),
  );

  expect(open).toHaveBeenCalledWith({
    id: "checkout",
    version: null,
    expanded: true,
    entry: { kind: "screen", id: "pay", focus: true },
  });
});

test("a step of your own that is no review says where it is and only opens", async () => {
  const timestamp = new Date().toISOString();
  bridge.list.mockResolvedValue({ day: timestamp.slice(0, 10), rows: [] });
  const entry: Entry = {
    id: 82,
    reference: "T-AB2",
    title: "Publish the release notes",
    kind: "status",
    to_value: "In progress",
    from_value: "In progress",
    to_project_status: { id: "publish", name: "Publish", color: "teal" },
    timestamp,
    read: true,
    editing_agent: "Codex",
    review_cycle: {
      id: "publish",
      plan_id: null,
      plan_name: null,
      started_at: null,
      deferred_until: null,
    },
  };
  const attention: Attention = {
    entries: [entry],
    reviewHistoryNumbers: new Map([[entry.reference, 3]]),
    statuses: new Map(),
    reminders: new Map(),
    latestStatusChanges: new Map(),
    loading: false,
    needsCount: 1,
    waitingChats: [],
    chats: [],
    error: null,
    reload: vi.fn(),
  };
  render(
    <InboxAttentionContext value={attention}>
      <Today />
    </InboxAttentionContext>,
    { wrapper: TestReads },
  );
  const open = await screen.findByRole("button", {
    name: "Open Publish the release notes",
  });
  expect(
    screen.getByText("Codex moved it to Publish, waiting for you"),
  ).toBeTruthy();
  const noAnswers = () => {
    for (const name of ["Move to Done", "Accept", "Ask for a change"]) {
      expect(screen.queryByRole("button", { name })).toBeNull();
      expect(screen.queryByRole("menuitem", { name })).toBeNull();
    }
  };
  fireEvent.click(open);
  expect(screen.getByRole("region", { name: entry.title })).toBeTruthy();
  noAnswers();
  fireEvent.contextMenu(
    screen.getByRole("button", { name: /Codex moved it to Publish/ }),
  );
  await screen.findByRole("menu");
  noAnswers();
});
