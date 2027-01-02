// @vitest-environment jsdom
import { chooseFilter } from "@/test/filters";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import { Profiler } from "react";
import { App } from "@/app/App";
import { preloadAllLazyViews } from "@/app/lazy-view";
import { ticketAgentFixtures } from "@/features/chats/ticket-agent-fixtures";
import { ChatClientContext } from "@/features/chats/client";
import {
  createHostChatClient,
  tauriBridge,
} from "@/features/chats/host-client";
import { createMockChatClient } from "@/features/chats/mock-client";
import type { FindFilter, Ticket, ExternalSource } from "@/lib/api/client";
import {
  bridgeDefault,
  sidebarCountsFixture,
  unknownCommands,
} from "@/test/bridge-defaults";
import { applyTokens, rootTokens } from "@/test/motion-tokens";
import { spring } from "@/lib/motion-tokens";
import { MotionProvider } from "@/components/ui/motion";
import { freezeMotionClock, frames } from "@/test/motion-clock";
import { DraftRecoveryProvider } from "@/lib/draft-recovery";
import type { DraftRetention } from "@/lib/api/attachments";
import { isMacPlatform } from "@/lib/platform";
import { deferred } from "@/lib/workspace-reads/test-support";

const bridge = vi.hoisted(() => ({
  invoke: vi.fn(),
  request: vi.fn(),
  directRows: false,
}));
// Counts reads of the spring tokens; each one still reads the real tokens.
vi.mock("@/lib/motion-tokens", async (original) => {
  const actual = await original<typeof import("@/lib/motion-tokens")>();
  return { ...actual, spring: vi.fn(actual.spring) };
});
vi.mock("@tauri-apps/api/core", async () => {
  const { withTicketRowFixtures } = await import("@/test/ticket-row-fixtures");
  const invoke = withTicketRowFixtures(bridge.invoke, () => bridge.directRows);
  return {
    invoke: (command: string, args: unknown) => {
      bridge.request(command, args);
      return invoke(command, args);
    },
  };
});
vi.mock("@uiw/react-codemirror", () => ({ default: () => null }));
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
Element.prototype.scrollIntoView = () => {};

beforeAll(async () => {
  await preloadAllLazyViews();
});

function ticket(id: number, status = "Todo"): Ticket {
  return {
    id: String(id),
    local_number: id,
    reference: `T-KQ${id}`,
    title: `Ticket ${id}`,
    body: "",
    status,
    trashed: false,
    tags: [],
    project_id: null,
    plan_id: null,
    availability: status === "Todo" ? "Ready" : null,
    parent: null,
    children: [],
    prerequisites: [],
  };
}
function external(overrides: Partial<ExternalSource> = {}): ExternalSource {
  return {
    provider: "github",
    provider_name: "GitHub",
    place: "sample/repo",
    number: "#98",
    id: "98",
    locator: "sample/repo#98",
    display: "sample/repo#98",
    url: "https://github.com/sample/repo/issues/98",
    origin: "imported",
    ownership: "external",
    state: { category: "open", name: "Open" },
    closure_unrecognized: false,
    last_refreshed_at: null,
    last_attempt_at: null,
    last_error: null,
    content_locked: true,
    status_locked: false,
    status_choices: ["Todo", "In progress", "In review"],
    duplicate_target: null,
    ...overrides,
  };
}
let saved: Ticket[];
let change = 0;
let countOverride: (() => Promise<unknown>) | null = null;
let readOverride: ((filter: FindFilter) => Promise<unknown> | null) | null =
  null;
let writeOverride:
  | ((args: {
      references: string[];
      status: string;
      requestId: string;
    }) => Promise<Ticket[]>)
  | null = null;
function matching(filter: FindFilter) {
  return saved.filter(
    (item) =>
      (!filter.status || item.status === filter.status) &&
      (!filter.query || item.title.includes(filter.query)) &&
      (!filter.availability || item.availability === filter.availability) &&
      (!filter.project || item.project_id === filter.project) &&
      (!filter.unlinked || item.project_id === null) &&
      (!filter.plan || item.plan_id === filter.plan) &&
      (!filter.family || item.parent?.reference === filter.family) &&
      filter.tags.every((tag) => item.tags.includes(tag)),
  );
}
function counts(items: Ticket[]) {
  return {
    total: items.length,
    todo: items.filter((t) => t.status === "Todo").length,
    in_progress: items.filter((t) => t.status === "In progress").length,
    in_review: items.filter((t) => t.status === "In review").length,
    done: items.filter((t) => t.status === "Done").length,
    canceled: items.filter((t) => t.status === "Canceled").length,
    duplicate: items.filter((t) => t.status === "Duplicate").length,
  };
}
beforeEach(() => {
  vi.useFakeTimers();
  bridge.directRows = false;
  saved = [ticket(1), ticket(2, "In review")];
  change = 0;
  readOverride = null;
  countOverride = null;
  writeOverride = null;
  bridge.invoke.mockImplementation(
    async (
      command: string,
      args?: {
        filter?: FindFilter;
        withContinuation?: boolean;
        reference?: string;
        references?: string[];
        status?: string;
        requestId?: string;
        patch?: { status?: string };
      },
    ) => {
      if (command === "workspace_change_token") return change;
      if (command === "sidebar_counts") return sidebarCountsFixture(saved);
      if (command === "list_projects")
        return [
          {
            id: "project",
            name: "Sample project",
            path: "/sample",
            paths: ["/sample"],
          },
        ];
      if (command === "list_plans")
        return [
          { id: "plan", name: "Release plan", archived: false, purpose: "" },
        ];
      if (command === "find_tickets_with_updates" && args?.filter) {
        const override = readOverride?.(args.filter);
        if (override) return override;
        const { offset, limit } = args.filter;
        if (limit > (args.withContinuation ? 51 : 50))
          throw new Error("Desktop search batches must remain bounded");
        return matching(args.filter)
          .slice(offset, offset + limit)
          .map((ticket) => ({
            ticket,
            latest_update: ticket.progress_summary ?? null,
          }));
      }
      if (command === "count_tickets" && args?.filter)
        return countOverride?.() ?? counts(matching(args.filter));
      if (command === "show_ticket")
        return saved.find((item) => item.reference === args?.reference);
      if (
        command === "change_ticket" &&
        args?.reference &&
        args.patch?.status
      ) {
        const {
          reference,
          patch: { status },
          requestId,
        } = args;
        if (writeOverride)
          return (
            await writeOverride({
              references: [reference],
              status,
              requestId: requestId ?? "palette",
            })
          )[0];
        saved = saved.map((item) =>
          item.reference === reference
            ? { ...item, status, availability: null, duplicate_of: null }
            : item,
        );
        return saved.find((item) => item.reference === reference);
      }
      if (
        command === "bulk_status" &&
        args?.references &&
        args.status &&
        args.requestId
      ) {
        if (
          saved.some(
            (item) =>
              args.references?.includes(item.reference) &&
              item.status === "Duplicate" &&
              args.status !== "Duplicate",
          )
        )
          throw {
            code: "batch_operation",
            index: 0,
            message:
              "Open the duplicate and remove its link before changing its status",
          };
        if (writeOverride)
          return writeOverride({
            references: args.references,
            status: args.status,
            requestId: args.requestId,
          });
        saved = saved.map((item) =>
          args.references?.includes(item.reference)
            ? {
                ...item,
                status: args.status!,
                availability: null,
                duplicate_of: null,
              }
            : item,
        );
        return saved.filter((item) =>
          args.references?.includes(item.reference),
        );
      }
      return bridgeDefault(command, args);
    },
  );
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.useRealTimers();
  bridge.invoke.mockReset();
  bridge.request.mockClear();
  localStorage.clear();
  expect(unknownCommands.splice(0)).toEqual([]);
});
async function settle(ms = 0) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
}
/** The Layout choice lives in the Display menu; open it when it is closed. */
function layoutRadio(name: "List" | "Board") {
  if (!screen.queryByRole("radio", { name }))
    fireEvent.click(screen.getByRole("button", { name: /^Display/ }));
  return screen.getByRole("radio", { name });
}
function chooseLayout(name: "List" | "Board") {
  fireEvent.click(layoutRadio(name));
}
async function showBoard() {
  chooseLayout("Board");
  await settle();
}
async function chooseStatus(reference: string, status: string) {
  const trigger = screen.getByRole("button", {
    name: new RegExp(`^Change status of ${reference}, current status:`),
  });
  trigger.focus();
  fireEvent.keyDown(trigger, { key: "Enter" });
  await settle();
  fireEvent.click(screen.getByRole("menuitemradio", { name: status }));
  await settle();
}

test.each(["loading", "failed", "ready"] as const)(
  "board cards retain the review wording with the harness catalog %s",
  async (catalogState) => {
    const updated = "2026-11-10T10:00:00Z";
    saved = ["Codex", "Custom agent", null, "local-person"].map(
      (editing_agent, index) => ({
        ...ticket(index + 1, "In review"),
        progress_summary: {
          activity_id: String(index),
          brief: { text: "Verified the fix", truncated: false },
          reported_at: updated,
          updated_at: updated,
          editing_agent,
          supporting_document_id: null,
        },
      }),
    );
    let resolveCatalog!: (value: unknown) => void;
    let rejectCatalog!: (reason: Error) => void;
    const catalog = new Promise((resolve, reject) => {
      resolveCatalog = resolve;
      rejectCatalog = reject;
    });
    const host = tauriBridge();
    const client = createHostChatClient({
      ...host,
      invoke: (command, args) =>
        command === "chat_harness_catalog"
          ? catalog
          : host.invoke(command, args),
      listen: async () => () => {},
    });
    localStorage.setItem(
      "ticketd.preferences",
      JSON.stringify({ ticketLayout: "board" }),
    );
    render(
      <ChatClientContext value={client}>
        <App />
      </ChatClientContext>,
    );
    await settle();
    const codexCard = screen.getByRole("button", {
      name: /T-KQ1 In review.*Ticket 1/,
    });
    if (catalogState === "failed")
      rejectCatalog(new Error("Catalog unavailable"));
    if (catalogState === "ready")
      resolveCatalog(await createMockChatClient().harnessCatalog());
    await settle();

    expect(within(codexCard).getByText("Ready for review")).toBeTruthy();
    const mark = within(codexCard).queryByRole("img", { name: "Codex" });
    if (catalogState === "ready")
      expect(mark?.hasAttribute("data-dim")).toBe(false);
    else expect(mark).toBeNull();
    const customCard = screen.getByRole("button", {
      name: /T-KQ2 In review.*Ticket 2/,
    });
    expect(within(customCard).getByText("Ready for review")).toBeTruthy();
    expect(within(customCard).queryByRole("img")).toBeNull();
    for (const number of [3, 4]) {
      const humanCard = screen.getByRole("button", {
        name: new RegExp(`T-KQ${number} In review.*Ticket ${number}`),
      });
      expect(within(humanCard).queryByText("Ready for review")).toBeNull();
      expect(within(humanCard).queryByRole("img")).toBeNull();
    }

    chooseLayout("List");
    await settle(200);
    const listRow = (number: number) =>
      within(
        screen.getByRole("button", {
          name: new RegExp(`T-KQ${number}.*Ticket ${number}`),
        }),
      );
    expect(listRow(1).getByText("Ready for review")).toBeTruthy();
    expect(listRow(2).getByText("Ready for review")).toBeTruthy();
    expect(listRow(3).queryByText("Ready for review")).toBeNull();
    expect(listRow(4).queryByText("Ready for review")).toBeNull();
  },
);

test("Display holds Layout and Rows; both persist and the header carries no toggles", async () => {
  render(<App />);
  await settle();
  expect(screen.queryByRole("radiogroup", { name: "Layout" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: /^Display/ }));
  expect(layoutRadio("List").getAttribute("aria-checked")).toBe("true");
  fireEvent.click(screen.getByRole("radio", { name: "Detailed" }));
  fireEvent.click(screen.getByRole("radio", { name: "One line" }));
  expect(
    JSON.parse(localStorage.getItem("ticketd.preferences")!).ticketRows,
  ).toBe("simple");
  expect(
    screen
      .getByRole("radio", { name: "One line" })
      .getAttribute("aria-checked"),
  ).toBe("true");
  chooseLayout("Board");
  await settle();
  expect(layoutRadio("Board").getAttribute("aria-checked")).toBe("true");
});

test("an open card peeks over the board, which keeps its width, and the list split survives", async () => {
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(1000);
  render(<App />);
  await settle();
  fireEvent.click(screen.getByRole("button", { name: /T-KQ1.*Ticket 1/ }));
  await settle();
  fireEvent.change(screen.getByRole("textbox", { name: "Title" }), {
    target: { value: "Keep this unsaved draft" },
  });
  const separator = () =>
    screen.queryByRole("separator", { name: "Resize ticket list" });
  const size = () => Number(separator()?.getAttribute("aria-valuenow"));
  fireEvent.keyDown(separator()!, { key: "ArrowRight" });
  await settle();
  const listSize = size();
  await showBoard();
  // The open card is a peek over the board: no split to resize (S5).
  expect(
    document.querySelector(".ticket-workspace")?.hasAttribute("data-peek"),
  ).toBe(true);
  expect(screen.getByRole("button", { name: "Back to Board" })).toBeTruthy();
  expect(
    screen.queryByRole("group", { name: "Position in the list" }),
  ).toBeNull();
  // Escape closes the peek (a first one may close an open tooltip).
  for (let press = 0; press < 2; press++)
    fireEvent.keyDown(document.getElementById("detail-heading")!, {
      key: "Escape",
    });
  await settle();
  expect(
    document.querySelector(".ticket-workspace")?.hasAttribute("data-peek"),
  ).toBe(false);
  fireEvent.click(screen.getByRole("button", { name: /T-KQ1.*Ticket 1/ }));
  await settle();
  chooseLayout("List");
  await settle();
  expect(size()).toBeCloseTo(listSize);
  expect(screen.getByRole("textbox", { name: "Title" })).toHaveProperty(
    "value",
    "Keep this unsaved draft",
  );
});

test("the board peek shows the review card and folds the description before opening the full ticket", async () => {
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(1000);
  const overview = "The board can review a handoff.";
  const detail = "Check the result in both themes.";
  saved = [
    {
      ...ticket(2, "In review"),
      body: `## Outcome\n\n${overview}\n\n## Acceptance criteria\n\n- [ ] ${detail}`,
    },
  ];
  render(<App />);
  await settle();
  await showBoard();
  fireEvent.click(
    screen.getByRole("button", { name: /T-KQ2 In review.*Ticket 2/ }),
  );
  await settle();

  const card = screen.getByRole("region", { name: "Ready for review" });
  expect(
    within(card).getByRole("button", { name: "Move to Done" }),
  ).toBeTruthy();
  expect(screen.getByRole("heading", { name: "Outcome" })).toBeTruthy();
  expect(screen.getByText(overview)).toBeTruthy();
  expect(
    screen.queryByRole("heading", { name: "Acceptance criteria" }),
  ).toBeNull();
  const fold = screen.getByRole("button", {
    name: "1 more section: Acceptance criteria",
  });
  expect(fold.getAttribute("aria-expanded")).toBe("false");
  fireEvent.click(
    within(card).getByRole("button", { name: "Acceptance 0 of 1" }),
  );
  expect(fold.getAttribute("aria-expanded")).toBe("true");
  expect(
    screen.getByRole("heading", { name: "Acceptance criteria" }),
  ).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "Open ticket" }));
  await settle();
  expect(screen.getByRole("textbox", { name: "Title" })).toHaveProperty(
    "value",
    "Ticket 2",
  );
  expect(
    screen.getByRole("heading", { name: "Acceptance criteria" }),
  ).toBeTruthy();
});

test("a Document in the Board Peek opens the update that mentions it", async () => {
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(1000);
  const activity = {
    id: "update-1",
    ticket_id: "1",
    brief: "The update that mentions the rollout notes.",
    reported_at: "2026-11-25T10:00:00Z",
    updated_at: "2026-11-25T10:00:00Z",
    editing_agent: null,
  };
  const documentLink = {
    source_id: "1",
    source_kind: "ticket",
    target_kind: "document",
    passage: "",
    source_label: "T-KQ1",
    source_trashed: false,
    target_trashed: false,
    explicit: false,
  };
  const invoke = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation((command, args) => {
    if (command === "document_context_links") {
      return [
        [
          {
            ...documentLink,
            target_id: "d-update",
            target_label: "Rollout notes",
            activity_id: activity.id,
          },
          {
            ...documentLink,
            target_id: "d-body",
            target_label: "Setup guide",
          },
        ],
        [],
      ];
    }
    if (command === "activity_feed") return [{ type: "authored", activity }];
    if (command === "get_activity") return activity;
    if (command === "show_document") {
      return {
        id: args?.id,
        title: null,
        body: "Preview text",
        created_at: activity.reported_at,
        updated_at: activity.updated_at,
        trashed: false,
      };
    }
    return invoke(command, args);
  });
  render(<App />);
  await settle();
  await showBoard();
  fireEvent.click(screen.getByRole("button", { name: /T-KQ1 Todo.*Ticket 1/ }));
  await settle();

  expect(screen.getByRole("button", { name: "Open ticket" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Setup guide" })).toBeTruthy();
  expect(
    screen.queryByRole("button", {
      name: "Edit description to remove Setup guide",
    }),
  ).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Go to the update" }));
  await settle(50);

  const selected = screen.getByRole("listitem", { name: "Selected update" });
  expect(within(selected).getByText(activity.brief)).toBeTruthy();
  expect(document.activeElement).toBe(selected);
});

test("R opens the full ticket's update composer when the board peek has no Reply", async () => {
  await import("@/features/markdown/MarkdownEditor");
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(1000);
  render(<App />);
  await settle();
  await showBoard();
  fireEvent.click(screen.getByRole("button", { name: /^Display/ }));
  await settle();
  fireEvent.click(screen.getByRole("button", { name: /T-KQ1 Todo.*Ticket 1/ }));
  await settle();

  expect(screen.queryByRole("heading", { name: "Activity" })).toBeNull();
  const open = screen.getByRole("button", { name: "Open ticket" });
  open.focus();
  fireEvent.keyDown(open, { key: "r" });
  await settle(50);

  expect(screen.getByRole("heading", { name: "Activity" })).toBeTruthy();
  const draft = screen.getByRole("textbox", { name: "New update rich text" });
  await settle(50);
  expect(document.activeElement).toBe(draft);
});

test("R recovers a card reply after the ticket leaves and returns to In progress", async () => {
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(1000);
  const active: Ticket = {
    ...ticket(2, "In progress"),
    progress_summary: {
      activity_id: "active-work-2",
      brief: { text: "Implementing board reply retention", truncated: false },
      reported_at: "2026-11-16T00:00:00Z",
      updated_at: "2026-11-16T00:00:00Z",
      editing_agent: "claude",
      supporting_document_id: null,
    },
  };
  saved = [active];
  const fallback = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    if (command === "latest_update") {
      const ref = (args as { reference?: string } | undefined)?.reference;
      return (
        saved.find((item) => item.reference === ref)?.progress_summary ?? null
      );
    }
    if (command === "draft_retentions") return [];
    if (command === "draft_cutover_pending") return false;
    if (command === "retain_draft") {
      const { draft } = args as { draft: DraftRetention };
      return { ...draft, revision: draft.revision + 1 };
    }
    return fallback(command, args);
  });
  render(
    <DraftRecoveryProvider>
      <App />
    </DraftRecoveryProvider>,
  );
  await settle();
  await showBoard();
  fireEvent.click(screen.getByRole("button", { name: /^Display/ }));
  await settle();
  fireEvent.click(
    screen.getByRole("button", { name: /T-KQ2 In progress.*Ticket 2/ }),
  );
  await settle();

  async function openReply() {
    const reply = screen.getByRole("button", { name: "Reply" });
    reply.focus();
    fireEvent.keyDown(reply, { key: "r" });
    await settle(50);
    return screen.getByRole("textbox", { name: "Reply" });
  }
  fireEvent.change(await openReply(), {
    target: { value: "Saved while waiting for review" },
  });
  saved = [{ ...active, status: "In review" }];
  change += 1;
  await settle(2000);
  expect(screen.getByRole("region", { name: "Ready for review" })).toBeTruthy();
  expect(bridge.invoke).toHaveBeenCalledWith("retain_draft", {
    draft: expect.objectContaining({
      payload: { brief: "Saved while waiting for review", requestId: null },
    }),
  });

  saved = [active];
  change += 1;
  await settle(2000);
  expect(await openReply()).toHaveProperty(
    "value",
    "Saved while waiting for review",
  );
});

test("a pending decision and its next review survive expanding the board peek", async () => {
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(1000);
  const first = ticket(2, "In review");
  saved = [first, ticket(3, "In review")];
  let finishWrite!: () => void;
  const pendingWrite = new Promise<void>((resolve) => {
    finishWrite = resolve;
  });
  const write = vi.fn(async () => {
    await pendingWrite;
    const done = { ...first, status: "Done", status_history_number: 8 };
    saved = saved.map((item) =>
      item.reference === first.reference ? done : item,
    );
    return [done];
  });
  writeOverride = write;
  render(<App />);
  await settle();
  await showBoard();
  fireEvent.click(
    screen.getByRole("button", { name: /T-KQ2 In review.*Ticket 2/ }),
  );
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Move to Done" }));
  await settle();
  expect(write).toHaveBeenCalledTimes(1);

  fireEvent.click(screen.getByRole("button", { name: "Open ticket" }));
  await settle();
  expect(screen.getByRole("textbox", { name: "Title" })).toHaveProperty(
    "value",
    "Ticket 2",
  );
  const move = screen.getByRole("button", { name: "Move to Done" });
  expect(move.getAttribute("aria-busy")).toBe("true");
  fireEvent.click(move);
  fireEvent.keyDown(move, {
    key: "Enter",
    [isMacPlatform() ? "metaKey" : "ctrlKey"]: true,
  });
  await settle();
  expect(write).toHaveBeenCalledTimes(1);

  finishWrite();
  await settle();
  const next = screen.getByRole("link", { name: "Next to review" });
  expect(next.getAttribute("href")).toBe("ticketd://ticket/T-KQ3");
  expect(document.activeElement).toBe(next);
  expect(screen.getByRole("button", { name: "Undo" })).toBeTruthy();
});

test("a stale next review refreshes the board queue and offers a newly eligible ticket", async () => {
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(1000);
  const first = ticket(2, "In review");
  const suggested = ticket(3, "In review");
  const replacement = ticket(4, "In progress");
  saved = [first, suggested, replacement];
  render(<App />);
  await settle();
  await showBoard();
  fireEvent.click(
    screen.getByRole("button", { name: /T-KQ2 In review.*Ticket 2/ }),
  );
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Move to Done" }));
  await settle();
  const next = screen.getByRole("link", { name: "Next to review" });
  expect(next.getAttribute("href")).toBe("ticketd://ticket/T-KQ3");

  saved = [
    { ...first, status: "Done" },
    { ...suggested, status: "Done" },
    { ...replacement, status: "In review" },
  ];
  // The saved tickets changed before the board's next refresh.
  expect(
    screen.queryByRole("button", { name: /T-KQ4 In review.*Ticket 4/ }),
  ).toBeNull();
  fireEvent.click(next);
  await settle();
  expect(next.getAttribute("href")).toBe("ticketd://ticket/T-KQ4");
  expect(screen.getByRole("region", { name: "Done" })).toBeTruthy();
  fireEvent.click(next);
  await settle();
  expect(screen.getByRole("region", { name: "Ready for review" })).toBeTruthy();
  expect(
    screen.getByRole("heading", { name: "Ticket 4", level: 1 }),
  ).toBeTruthy();
});

test("Ask for a change from the board peek posts the reason and keeps the decision in view", async () => {
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(1000);
  const review = ticket(2, "In review");
  saved = [review];
  const destination = deferred<string>();
  const fallback = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    if (command === "send_back_destination") return destination.promise;
    if (command === "send_back") {
      const sent = {
        ...review,
        status: "In progress",
        project_status: { id: "fixing", name: "Fixing", color: "teal" },
      };
      saved = [sent];
      return sent;
    }
    return fallback(command, args);
  });
  render(<App />);
  await settle();
  await showBoard();
  fireEvent.click(
    screen.getByRole("button", { name: /T-KQ2 In review.*Ticket 2/ }),
  );
  await settle();

  const card = within(screen.getByRole("region", { name: "Ready for review" }));
  fireEvent.click(card.getByRole("button", { name: "Ask for a change" }));
  const reason = "Please verify the shared shortcut.";
  fireEvent.change(
    card.getByRole("textbox", { name: "What needs to change?" }),
    {
      target: { value: reason },
    },
  );
  expect(card.getByText("Loading the return status…")).toBeTruthy();
  expect(card.getByRole("button", { name: "Ask for a change" })).toHaveProperty(
    "disabled",
    true,
  );
  destination.resolve("Fixing");
  await settle();
  expect(card.getByText("Moves the ticket to Fixing")).toBeTruthy();
  fireEvent.click(
    card.getByRole("button", { name: "Ask for a change · Fixing" }),
  );
  await settle();

  expect(bridge.invoke).toHaveBeenCalledWith("send_back", {
    reference: "T-KQ2",
    brief: reason,
    expectedStatusHistoryNumber: 0,
    requestId: expect.any(String),
  });
  const decision = within(
    screen.getByRole("region", { name: "Change requested" }),
  );
  expect(decision.getByText("Change requested · Fixing")).toBeTruthy();
  expect(decision.getByText(reason)).toBeTruthy();
  expect(screen.getByRole("button", { name: "Open ticket" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Undo" })).toBeTruthy();
});

test("saved-status feedback is the pane's status line, can be dismissed and does not return", async () => {
  saved = [ticket(1), ticket(3)];
  localStorage.setItem(
    "ticketd.preferences",
    JSON.stringify({ ticketLayout: "board" }),
  );
  render(<App />);
  await settle();
  fireEvent.click(screen.getByRole("button", { name: /^Filter by Ready/ }));
  await settle();
  const board = screen.getByRole("region", { name: "Ticket status board" });
  const top = board.getBoundingClientRect().top;
  await chooseStatus("T-KQ1", "In progress");
  const message =
    "Moved T-KQ1 to In progress. It no longer matches the filters";
  const notice = screen.getByText(message).closest('[role="status"]')!;
  // Nothing is inserted above the columns (list B-04): the line floats.
  expect(notice.getAttribute("data-slot")).toBe("status-line");
  expect(board.getBoundingClientRect().top).toBe(top);
  fireEvent.click(
    within(notice as HTMLElement).getByRole("button", { name: "Dismiss" }),
  );
  expect(screen.queryByText(message)).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "All tickets" }));
  await settle();
  expect(screen.queryByText(message)).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: /^Filter by Ready/ }));
  await settle();
  expect(screen.queryByText(message)).toBeNull();
  await chooseStatus("T-KQ3", "In review");
  expect(
    screen.getByText(
      "Moved T-KQ3 to In review. It no longer matches the filters",
    ),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));
  expect(
    screen.queryByText(
      "Moved T-KQ3 to In review. It no longer matches the filters",
    ),
  ).toBeNull();
  // Closing the line keeps focus in the pane, never on the page.
  expect(document.activeElement?.closest(".ticket-list")).toBeTruthy();
});

test("right-click on a card rings it, opens its menu and changes status with Undo", async () => {
  saved = [ticket(1), ticket(2, "In review")];
  render(<App />);
  await settle();
  await showBoard();
  const card = screen.getByRole("button", { name: /T-KQ1.*Ticket 1/ });
  fireEvent.contextMenu(card);
  await settle();
  expect(screen.getByRole("menu", { name: "T-KQ1 actions" })).toBeTruthy();
  expect(card.getAttribute("data-ctx-target")).toBe("card");
  // The right-click opened no detail pane and selected nothing.
  expect(card.getAttribute("aria-pressed")).toBe("false");
  expect(screen.queryByRole("menu", { name: /column actions/ })).toBeNull();
  fireEvent.click(screen.getByRole("menuitem", { name: "Status" }));
  await settle();
  fireEvent.click(screen.getByRole("menuitemradio", { name: "In progress" }));
  await settle();
  expect(saved.find((item) => item.reference === "T-KQ1")?.status).toBe(
    "In progress",
  );
  const notice = screen
    .getByText(/Moved T-KQ1 to In progress/)
    .closest('[role="status"]')!;
  fireEvent.click(
    within(notice as HTMLElement).getByRole("button", { name: "Undo" }),
  );
  await settle();
  expect(saved.find((item) => item.reference === "T-KQ1")?.status).toBe("Todo");
});

test("right-click on empty column space offers Add and Fold for that column", async () => {
  saved = [ticket(1, "In review")];
  render(<App />);
  await settle();
  await showBoard();
  const body = (name: string) =>
    screen
      .getByRole("region", { name })
      .querySelector<HTMLElement>(".board-column-body")!;
  fireEvent.contextMenu(body("In review column"));
  await settle();
  const menu = screen.getByRole("menu", { name: "In review column actions" });
  expect(
    within(menu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent),
  ).toEqual(["Add In review ticket…", "Fold In review"]);
  expect(within(menu).queryByText(/Select all/)).toBeNull();
  fireEvent.keyDown(menu, { key: "Escape" });
  await settle();
  // A default-folded column offers Fold once open.
  fireEvent.click(screen.getByRole("button", { name: /^Show Canceled/ }));
  await settle();
  fireEvent.contextMenu(body("Canceled column"));
  await settle();
  expect(
    within(screen.getByRole("menu", { name: "Canceled column actions" }))
      .getAllByRole("menuitem")
      .map((item) => item.textContent),
  ).toEqual(["Add Canceled ticket…", "Fold Canceled"]);
});

test("any column folds from its right-click menu and unfolds like Canceled", async () => {
  saved = [ticket(1, "In review")];
  render(<App />);
  await settle();
  await showBoard();
  const column = () => screen.getByRole("region", { name: "In review column" });
  expect(column().hasAttribute("data-folded")).toBe(false);
  fireEvent.contextMenu(
    column().querySelector<HTMLElement>(".board-column-body")!,
  );
  await settle();
  fireEvent.click(
    within(
      screen.getByRole("menu", { name: "In review column actions" }),
    ).getByRole("menuitem", { name: "Fold In review" }),
  );
  await settle();
  expect(column().hasAttribute("data-folded")).toBe(true);
  expect(column().getAttribute("data-reveal")).toBe("fold");
  // Canceled is still folded by default and untouched.
  expect(
    screen
      .getByRole("region", { name: "Canceled column" })
      .hasAttribute("data-folded"),
  ).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: /^Show In review/ }));
  await settle();
  expect(column().hasAttribute("data-folded")).toBe(false);
  expect(column().getAttribute("data-reveal")).toBe("open");
  // The header control folds it again.
  fireEvent.click(screen.getByRole("button", { name: "Fold In review" }));
  expect(column().hasAttribute("data-folded")).toBe(true);
});

test("right-clicking a Board column header opens its column menu", async () => {
  saved = [ticket(1, "Todo")];
  render(<App />);
  await settle();
  await showBoard();
  const column = screen.getByRole("region", { name: "Todo column" });
  const header = column.querySelector<HTMLElement>(".board-column-header")!;
  fireEvent.contextMenu(header);
  await settle();
  const menu = screen.getByRole("menu", { name: "Todo column actions" });
  expect(
    within(menu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent),
  ).toEqual(["Add Todo ticket…", "Fold Todo"]);
});

function boardGeometry() {
  const board = screen.getByRole("region", { name: "Ticket status board" });
  vi.spyOn(board, "getBoundingClientRect").mockReturnValue(
    new DOMRect(0, 0, 1680, 600),
  );
  within(board)
    .getAllByRole("region")
    .forEach((column, index) => {
      vi.spyOn(column, "getBoundingClientRect").mockReturnValue(
        new DOMRect(index * 280, 0, 280, 600),
      );
    });
  return board;
}
function startDrag(reference = "T-KQ1", x = 100) {
  const card = screen.getByRole("button", {
    name: new RegExp(`${reference}.*Ticket`),
  });
  card.focus();
  fireEvent.pointerDown(card, {
    pointerId: 1,
    pointerType: "mouse",
    button: 0,
    clientX: x,
    clientY: 100,
  });
  return card;
}
function movePointer(x: number, y = 100) {
  fireEvent.pointerMove(window, {
    pointerId: 1,
    pointerType: "mouse",
    clientX: x,
    clientY: y,
  });
}
function releasePointer(x: number, y = 100) {
  fireEvent.pointerUp(window, {
    pointerId: 1,
    pointerType: "mouse",
    clientX: x,
    clientY: y,
  });
}

test("pointer dragging into an empty column saves through the card status action without opening detail", async () => {
  render(<App />);
  await settle();
  await showBoard();
  boardGeometry();
  const card = startDrag();
  movePointer(400);
  expect(
    screen.getByText("Drop to change status to In progress."),
  ).toBeTruthy();
  releasePointer(400);
  // Browsers dispatch a click after pointerup, including after a captured drag.
  fireEvent.click(card, { detail: 1 });
  await settle(20);
  expect(bridge.invoke).toHaveBeenCalledWith("change_ticket", {
    reference: "T-KQ1",
    patch: { status: "In progress", expected_status: "Todo" },
    requestId: expect.any(String),
  });
  expect(
    bridge.invoke.mock.calls.filter(([command]) => command === "change_ticket"),
  ).toHaveLength(1);
  expect(
    within(
      screen.getByRole("region", { name: "In progress column" }),
    ).getByText("Ticket 1"),
  ).toBeTruthy();
  expect(screen.getByText("Moved T-KQ1 to In progress")).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: "Close ticket details" }),
  ).toBeNull();
});

test("pointer moves within one column move only the preview; React commits only when the target changes", async () => {
  let commits = 0;
  render(
    <Profiler id="app" onRender={() => (commits += 1)}>
      <App />
    </Profiler>,
  );
  await settle();
  await showBoard();
  boardGeometry();
  startDrag();
  movePointer(400);
  expect(
    screen.getByText("Drop to change status to In progress."),
  ).toBeTruthy();
  const before = commits;
  for (let x = 401; x < 431; x++) movePointer(x, 120);
  expect(commits).toBe(before);
  const preview = document.querySelector<HTMLElement>(
    "[data-board-drag-preview]",
  )!;
  // The preview follows the pointer, less where the card was grabbed (x 100 → 0).
  expect(preview.style.getPropertyValue("--drag-x")).toBe("330px");
  expect(preview.style.getPropertyValue("--drag-y")).toBe("20px");
  movePointer(700);
  expect(commits).toBeGreaterThan(before);
  expect(screen.getByText("Drop to change status to In review.")).toBeTruthy();
  releasePointer(-50);
});

test("same-column and outside drops, Escape and pointer cancellation preserve saved state and focus", async () => {
  render(<App />);
  await settle();
  await showBoard();
  boardGeometry();
  const card = startDrag();
  movePointer(140);
  releasePointer(140);
  startDrag();
  movePointer(400);
  releasePointer(400, 700);
  startDrag();
  movePointer(400);
  fireEvent.pointerCancel(window, { pointerId: 1 });
  releasePointer(400);
  startDrag();
  movePointer(400);
  fireEvent.keyDown(window, { key: "Escape" });
  expect(
    screen.queryByText("Drop to change status to In progress."),
  ).toBeNull();
  releasePointer(400);
  await settle();
  expect(
    bridge.invoke.mock.calls.filter(([command]) => command === "change_ticket"),
  ).toHaveLength(0);
  expect(document.activeElement).toBe(card);
  // A canceled mouse drag must not swallow the next keyboard activation.
  fireEvent.click(card, { detail: 0 });
  await settle();
  expect(
    screen.getByRole("button", { name: "Close ticket details" }),
  ).toBeTruthy();
});

test("a pointer held at the board edge scrolls to offscreen destinations and column contents", async () => {
  render(<App />);
  await settle();
  await showBoard();
  const board = boardGeometry();
  vi.mocked(board.getBoundingClientRect).mockReturnValue(
    new DOMRect(0, 0, 560, 600),
  );
  Object.defineProperties(board, {
    scrollWidth: { configurable: true, value: 1680 },
    clientWidth: { configurable: true, value: 560 },
  });
  const column = screen.getByRole("region", { name: "In progress column" });
  // The column header names the status, so every empty column reads alike and
  // the copy never wraps beside its action.
  expect(within(column).getByText("No tickets")).toBeTruthy();
  const body = column.querySelector<HTMLElement>(".board-column-body")!;
  vi.spyOn(body, "getBoundingClientRect").mockReturnValue(
    new DOMRect(280, 32, 280, 568),
  );
  Object.defineProperties(body, {
    scrollHeight: { configurable: true, value: 1200 },
    clientHeight: { configurable: true, value: 568 },
  });
  startDrag();
  movePointer(550, 590);
  await settle(64);
  expect(board.scrollLeft).toBeGreaterThan(0);
  expect(body.scrollTop).toBeGreaterThan(0);
  fireEvent.keyDown(window, { key: "Escape" });
  const position = board.scrollLeft;
  await settle(64);
  expect(board.scrollLeft).toBe(position);
  expect(
    bridge.invoke.mock.calls.filter(([command]) => command === "change_ticket"),
  ).toHaveLength(0);
});

test("drag respects external destinations and revalidates source changes made during a drag", async () => {
  saved[0] = { ...ticket(1), source: external() };
  render(<App />);
  await settle();
  await showBoard();
  boardGeometry();
  startDrag();
  movePointer(1000);
  expect(screen.queryByText("Drop to change status to Done.")).toBeNull();
  expect(
    within(screen.getByRole("region", { name: "Done column" })).getByText(
      "Can't move here",
    ),
  ).toBeTruthy();
  releasePointer(1000);
  startDrag();
  movePointer(400);
  saved[0] = {
    ...ticket(1, "Done"),
    source: external({ status_choices: [], status_locked: true }),
  };
  releasePointer(400);
  await settle();
  expect(
    bridge.invoke.mock.calls.filter(([command]) => command === "change_ticket"),
  ).toHaveLength(0);
  expect(screen.getByRole("alert").textContent).toContain(
    "The result couldn't be confirmed",
  );
});

test("a pending dragged ticket cannot be dragged again or changed through its menu", async () => {
  let finish: ((value: Ticket[]) => void) | undefined;
  writeOverride = () =>
    new Promise((resolve) => {
      finish = resolve;
    });
  render(<App />);
  await settle();
  await showBoard();
  boardGeometry();
  startDrag();
  movePointer(400);
  releasePointer(400);
  await settle();
  startDrag();
  movePointer(1000);
  expect(screen.queryByText("Drop to change status to Done.")).toBeNull();
  releasePointer(1000);
  expect(
    screen.getByRole("button", {
      name: /^Change status of T-KQ1, current status:/,
    }),
  ).toHaveProperty("disabled", true);
  expect(
    bridge.invoke.mock.calls.filter(([command]) => command === "change_ticket"),
  ).toHaveLength(1);
  saved[0] = ticket(1, "In progress");
  finish?.([saved[0]]);
  await settle();
});

test("dropping in Duplicate opens the shared review without moving until confirmation", async () => {
  render(<App />);
  await settle();
  await showBoard();
  boardGeometry();
  startDrag();
  movePointer(1500);
  releasePointer(1500);
  await settle();
  expect(
    screen.getByRole("heading", { name: "Mark T-KQ1 as a duplicate" }),
  ).toBeTruthy();
  expect(saved[0]?.status).toBe("Todo");
  expect(
    bridge.invoke.mock.calls.filter(([command]) => command === "change_ticket"),
  ).toHaveLength(0);
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  await settle(20);
  expect(
    within(screen.getByRole("region", { name: "Todo column" })).getByText(
      "Ticket 1",
    ),
  ).toBeTruthy();
});

test("a column empty because of Ready filtering accepts a drag and explains the saved disappearance", async () => {
  localStorage.setItem(
    "ticketd.preferences",
    JSON.stringify({ ticketLayout: "board" }),
  );
  render(<App />);
  await settle();
  fireEvent.click(screen.getByRole("button", { name: /^Filter by Ready/ }));
  await settle();
  boardGeometry();
  startDrag();
  movePointer(400);
  releasePointer(400);
  await settle();
  expect(
    screen.getByText(
      "Moved T-KQ1 to In progress. It no longer matches the filters",
    ),
  ).toBeTruthy();
  // Nothing left: one empty state for the view, not six empty columns.
  const list = document.querySelector<HTMLElement>(".ticket-list")!;
  expect(within(list).queryByText("Ticket 1")).toBeNull();
  expect(within(list).getByText("No Ready tickets")).toBeTruthy();
});

test("choosing the saved status does not write, and a pending card cannot submit another move", async () => {
  let finish: ((value: Ticket[]) => void) | undefined;
  writeOverride = () =>
    new Promise((resolve) => {
      finish = resolve;
    });
  render(<App />);
  await settle();
  await showBoard();
  await chooseStatus("T-KQ1", "Todo");
  expect(
    bridge.invoke.mock.calls.filter(([command]) => command === "change_ticket"),
  ).toHaveLength(0);
  await chooseStatus("T-KQ1", "Done");
  expect(screen.getByText("Saving…")).toBeTruthy();
  expect(
    screen.getByRole("button", {
      name: /^Change status of T-KQ1, current status:/,
    }),
  ).toHaveProperty("disabled", true);
  expect(
    screen.getByRole("button", {
      name: /^Change status of T-KQ2, current status:/,
    }),
  ).toHaveProperty("disabled", false);
  fireEvent.keyDown(
    screen.getByRole("button", {
      name: /^Change status of T-KQ1, current status:/,
    }),
    { key: "Enter" },
  );
  await settle();
  expect(
    bridge.invoke.mock.calls.filter(([command]) => command === "change_ticket"),
  ).toHaveLength(1);
  await act(async () => {
    saved[0] = { ...ticket(1, "Done"), availability: null };
    finish?.([saved[0]]);
  });
  await settle(20);
  expect(screen.queryByText("Saving…")).toBeNull();
  expect(document.activeElement).toBe(
    screen.getByRole("button", {
      name: /^Change status of T-KQ1, current status:/,
    }),
  );
});

test("a failed save keeps its saved column and retries with the same request identity", async () => {
  let fail = true;
  writeOverride = async ({ status }) => {
    if (fail) throw new Error("Database busy");
    saved[0] = ticket(1, status);
    return [saved[0]];
  };
  render(<App />);
  await settle();
  await showBoard();
  boardGeometry();
  startDrag();
  movePointer(1200);
  releasePointer(1200);
  await settle();
  expect(screen.getByRole("alert").textContent).toContain(
    "The result couldn't be confirmed",
  );
  expect(
    within(screen.getByRole("region", { name: "Todo column" })).getByRole(
      "button",
      { name: /T-KQ1.*Ticket 1/ },
    ),
  ).toBeTruthy();
  expect(screen.queryByText("Moved T-KQ1 to Canceled")).toBeNull();
  fail = false;
  fireEvent.click(
    screen.getByRole("button", { name: "Retry status change for T-KQ1" }),
  );
  await settle();
  const writes = bridge.invoke.mock.calls.filter(
    ([command]) => command === "change_ticket",
  );
  expect(writes).toHaveLength(2);
  expect(writes[1]?.[1]).toEqual(writes[0]?.[1]);
  expect(screen.getByText("Moved T-KQ1 to Canceled")).toBeTruthy();
  expect(
    within(screen.getByRole("region", { name: "Canceled column" })).getByRole(
      "button",
      { name: /T-KQ1.*Ticket 1/ },
    ),
  ).toBeTruthy();
});

test("a lost response reconciles applied state and a historical replay never replaces newer saved status", async () => {
  let first = true;
  writeOverride = async () => {
    if (first) {
      first = false;
      saved[0] = ticket(1, "Done");
      throw new Error("Response lost");
    }
    return [ticket(1, "Done")];
  };
  render(<App />);
  await settle();
  await showBoard();
  await chooseStatus("T-KQ1", "Done");
  expect(screen.getByRole("alert").textContent).toContain("It is now Done.");
  expect(
    within(screen.getByRole("region", { name: "Done column" })).getByRole(
      "button",
      { name: /T-KQ1.*Ticket 1/ },
    ),
  ).toBeTruthy();
  saved[0] = ticket(1, "In review");
  fireEvent.click(
    screen.getByRole("button", { name: "Retry status change for T-KQ1" }),
  );
  await settle();
  expect(screen.getByText(/T-KQ1 is now In review/)).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Undo" })).toBeNull();
  expect(
    within(screen.getByRole("region", { name: "In review column" })).getByRole(
      "button",
      { name: /T-KQ1.*Ticket 1/ },
    ),
  ).toBeTruthy();
  expect(
    within(screen.getByRole("region", { name: "Done column" })).queryByRole(
      "button",
      { name: /T-KQ1.*Ticket 1/ },
    ),
  ).toBeNull();
  const writes = bridge.invoke.mock.calls.filter(
    ([command]) => command === "change_ticket",
  );
  expect(writes[1]?.[1]).toEqual(writes[0]?.[1]);
});

test("retrying an uncommitted Board move preserves a newer saved status", async () => {
  const fallback = bridge.invoke.getMockImplementation()!;
  let first = true;
  bridge.invoke.mockImplementation(async (command, args) => {
    if (command === "change_ticket" && args?.reference === "T-KQ1") {
      if (first) {
        first = false;
        throw new Error("Database busy");
      }
      const expected = args.patch?.expected_status;
      if (expected !== undefined && expected !== saved[0]?.status)
        throw { code: "conflict", message: "T-KQ1 changed" };
    }
    return fallback(command, args);
  });
  render(<App />);
  await settle();
  await showBoard();
  await chooseStatus("T-KQ1", "In progress");
  expect(saved[0]?.status).toBe("Todo");

  saved[0] = ticket(1, "In review");
  fireEvent.click(
    screen.getByRole("button", { name: "Retry status change for T-KQ1" }),
  );
  await settle();

  expect(saved[0]?.status).toBe("In review");
  expect(
    within(screen.getByRole("region", { name: "In review column" })).getByRole(
      "button",
      { name: /T-KQ1.*Ticket 1/ },
    ),
  ).toBeTruthy();
  expect(screen.getByRole("alert").textContent).toContain(
    "It is now In review.",
  );

  await chooseStatus("T-KQ1", "In progress");

  expect(saved[0]?.status).toBe("In progress");
  const writes = bridge.invoke.mock.calls
    .filter(([command]) => command === "change_ticket")
    .map(([, args]) => args);
  expect(writes[1]).toEqual(writes[0]);
  expect(writes[2]).toMatchObject({
    patch: { status: "In progress", expected_status: "In review" },
  });
  expect(writes[2]?.requestId).not.toEqual(writes[0]?.requestId);
});

/** Board, List and the Open Ticket all show the saved status of T-KQ1. */
async function expectEverywhere(status: string) {
  expect(
    within(screen.getByRole("region", { name: `${status} column` })).getByRole(
      "button",
      { name: /T-KQ1.*Ticket 1/ },
    ),
  ).toBeTruthy();
  chooseLayout("List");
  await settle();
  expect(
    document
      .querySelector('[data-ticket-reference="T-KQ1"]')
      ?.getAttribute("data-status"),
  ).toBe(status);
  fireEvent.click(screen.getByRole("button", { name: /T-KQ1.*Ticket 1/ }));
  await settle();
  expect(
    screen.getByRole("button", { name: `Status: ${status}` }),
  ).toBeTruthy();
}

test("a retry of a lost reply that no one else changed succeeds with the original request and stays undoable", async () => {
  let first = true;
  writeOverride = async ({ status }) => {
    saved[0] = ticket(1, status);
    if (first) {
      first = false;
      throw new Error("Response lost");
    }
    return [saved[0]];
  };
  render(<App />);
  await settle();
  await showBoard();
  await chooseStatus("T-KQ1", "In progress");
  fireEvent.click(
    screen.getByRole("button", { name: "Retry status change for T-KQ1" }),
  );
  await settle();
  const writes = bridge.invoke.mock.calls
    .filter(([command]) => command === "change_ticket")
    .map(([, args]) => args);
  expect(writes[1]).toEqual(writes[0]);
  expect(writes[0]).toMatchObject({
    patch: { status: "In progress", expected_status: "Todo" },
  });
  expect(screen.getByText("Moved T-KQ1 to In progress")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Undo" })).toBeTruthy();
});

test("a lost reply followed by an external change keeps In review everywhere and offers no stale Undo", async () => {
  let first = true;
  writeOverride = async ({ status }) => {
    if (first) {
      first = false;
      saved[0] = ticket(1, status);
      throw new Error("Response lost");
    }
    return [ticket(1, "In progress")];
  };
  render(<App />);
  await settle();
  await showBoard();
  await chooseStatus("T-KQ1", "In progress");
  expect(screen.getByRole("alert").textContent).toContain(
    "It is now In progress.",
  );
  saved[0] = ticket(1, "In review");
  fireEvent.click(
    screen.getByRole("button", { name: "Retry status change for T-KQ1" }),
  );
  await settle();
  expect(saved[0]?.status).toBe("In review");
  expect(screen.queryByRole("button", { name: "Undo" })).toBeNull();
  expect(screen.queryByText("Moved T-KQ1 to In review")).toBeNull();
  expect(
    screen.getByText(/T-KQ1 is now In review.*already saved/),
  ).toBeTruthy();
  // Column counts follow the saved status.
  const count = (column: string, tickets: number) =>
    within(
      screen.getByRole("region", { name: `${column} column` }),
    ).getByLabelText(`${tickets} matching tickets`);
  expect(count("Todo", 0)).toBeTruthy();
  expect(count("In review", 2)).toBeTruthy();
  await settle(20);
  // Focus stays on the card's status action, not lost to the page.
  expect(document.activeElement?.getAttribute("aria-label")).toMatch(
    /^Change status of T-KQ1/,
  );
  await expectEverywhere("In review");
  // The status filter matches the reconciled Ticket: both In review rows, no Todo.
  await chooseFilter("Status", "In review");
  await settle();
  expect(
    [...document.querySelectorAll("[data-ticket-reference]")].map((row) =>
      row.getAttribute("data-ticket-reference"),
    ),
  ).toEqual(["T-KQ1", "T-KQ2"]);
});

test("a refused move followed by an external change keeps In review everywhere and offers no stale Undo", async () => {
  const fallback = bridge.invoke.getMockImplementation()!;
  let first = true;
  bridge.invoke.mockImplementation(async (command, args) => {
    if (command === "change_ticket" && args?.reference === "T-KQ1") {
      if (first) {
        first = false;
        throw new Error("Database busy");
      }
      if (args.patch?.expected_status !== saved[0]?.status)
        throw { code: "conflict", message: "T-KQ1 changed" };
    }
    return fallback(command, args);
  });
  render(<App />);
  await settle();
  await showBoard();
  await chooseStatus("T-KQ1", "In progress");
  saved[0] = ticket(1, "In review");
  fireEvent.click(
    screen.getByRole("button", { name: "Retry status change for T-KQ1" }),
  );
  await settle();
  expect(saved[0]?.status).toBe("In review");
  expect(screen.queryByRole("button", { name: "Undo" })).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain(
    "It is now In review.",
  );
  await expectEverywhere("In review");
});

test("a successful status save refreshes queue filter counts immediately", async () => {
  const fallback = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(async (command, args) =>
    command === "sidebar_counts"
      ? {
          unread_inbox: 0,
          ready: saved.filter((item) => item.availability === "Ready").length,
          in_progress: saved.filter((item) => item.status === "In progress")
            .length,
        }
      : fallback(command, args),
  );
  render(<App />);
  await settle();
  await showBoard();
  expect(
    screen.getByRole("button", { name: "Filter by In progress, 0 tickets" }),
  ).toBeTruthy();
  await chooseStatus("T-KQ1", "In progress");
  expect(
    screen.getByRole("button", { name: "Filter by In progress, 1 ticket" }),
  ).toBeTruthy();
});

test("card menus honor core status choices, source closure exceptions and retained local provenance", async () => {
  saved = [
    { ...ticket(1), source: external() },
    {
      ...ticket(2),
      source: external({
        state: { category: "unknown", name: "Closed" },
        closure_unrecognized: true,
        status_choices: ["Todo", "Done", "Canceled"],
      }),
    },
    { ...ticket(3), source: external({ ownership: "local" }) },
  ];
  render(<App />);
  await settle();
  await showBoard();
  fireEvent.keyDown(
    screen.getByRole("button", {
      name: /^Change status of T-KQ1, current status:/,
    }),
    { key: "Enter" },
  );
  await settle();
  expect(
    screen
      .getByRole("menuitemradio", { name: "Done" })
      .getAttribute("aria-disabled"),
  ).toBe("true");
  expect(
    screen
      .getByRole("menuitemradio", { name: "In review" })
      .getAttribute("aria-disabled"),
  ).toBeNull();
  fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
  await settle();
  await chooseStatus("T-KQ2", "Canceled");
  expect(screen.getByText("Moved T-KQ2 to Canceled")).toBeTruthy();
  await chooseStatus("T-KQ3", "Done");
  expect(screen.getByText("Moved T-KQ3 to Done")).toBeTruthy();
});

test("ownership changes during a card save reconcile the saved state and permitted choices", async () => {
  writeOverride = async () => {
    saved[0] = {
      ...ticket(1, "Done"),
      source: external({
        status_locked: true,
        state: { category: "completed", name: "Closed" },
        status_choices: [],
      }),
    };
    throw new Error("GitHub owns this closure");
  };
  render(<App />);
  await settle();
  await showBoard();
  await chooseStatus("T-KQ1", "In progress");
  expect(screen.getByRole("alert").textContent).toContain("It is now Done.");
  expect(
    within(screen.getByRole("region", { name: "Done column" })).getByRole(
      "button",
      { name: /T-KQ1.*Ticket 1/ },
    ),
  ).toBeTruthy();
  fireEvent.keyDown(
    screen.getByRole("button", {
      name: /^Change status of T-KQ1, current status:/,
    }),
    { key: "Enter" },
  );
  await settle();
  expect(
    screen
      .getByRole("menuitemradio", { name: "In progress" })
      .getAttribute("aria-disabled"),
  ).toBe("true");
});

test("a failed pre-save read offers a working retry without writing stale card data", async () => {
  const fallback = bridge.invoke.getMockImplementation()!;
  let fail = true;
  bridge.invoke.mockImplementation(async (command, args) => {
    if (command === "show_ticket" && fail) throw new Error("Read unavailable");
    return fallback(command, args);
  });
  render(<App />);
  await settle();
  await showBoard();
  await chooseStatus("T-KQ1", "Done");
  expect(screen.getByRole("alert").textContent).toContain(
    "The result couldn't be confirmed",
  );
  expect(
    bridge.invoke.mock.calls.filter(([command]) => command === "change_ticket"),
  ).toHaveLength(0);
  fail = false;
  fireEvent.click(
    screen.getByRole("button", { name: "Retry status change for T-KQ1" }),
  );
  await settle();
  expect(screen.getByText("Moved T-KQ1 to Done")).toBeTruthy();
});

test("Duplicate uses the existing review and canceling either duplicate flow preserves saved relationships", async () => {
  render(<App />);
  await settle();
  await showBoard();
  await chooseStatus("T-KQ1", "Duplicate");
  expect(
    screen.getByRole("heading", { name: "Mark T-KQ1 as a duplicate" }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  await settle(20);
  expect(saved[0]?.status).toBe("Todo");
  expect(document.activeElement).toBe(
    screen.getByRole("button", {
      name: /^Change status of T-KQ1, current status:/,
    }),
  );
  saved[0] = { ...ticket(1, "Duplicate"), duplicate_of: "T-KQ2" };
  change++;
  await settle(2000);
  await chooseStatus("T-KQ1", "Todo");
  expect(
    screen.getByRole("heading", { name: "Change the status to Todo?" }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Keep duplicate" }));
  await settle(20);
  expect(saved[0]?.duplicate_of).toBe("T-KQ2");
  expect(saved[0]?.status).toBe("Duplicate");
  await chooseStatus("T-KQ1", "Todo");
  fireEvent.click(screen.getByRole("button", { name: "Change status" }));
  await settle();
  expect(saved[0]?.duplicate_of).toBeNull();
  expect(screen.getByText("Moved T-KQ1 to Todo")).toBeTruthy();
});

test("a lost duplicate review response reconciles its saved placement before retry", async () => {
  const fallback = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(async (command, args) => {
    if (command === "preview_duplicate_dependencies")
      return {
        source: "T-KQ1",
        canonical: "T-KQ2",
        mode: "duplicate",
        edges: [],
        waiting: [],
        replacement_issues: [],
      };
    if (command === "mark_duplicate_reviewed") {
      saved[0] = { ...ticket(1, "Duplicate"), duplicate_of: "T-KQ2" };
      throw new Error("Duplicate response lost");
    }
    return fallback(command, args);
  });
  render(<App />);
  await settle();
  await showBoard();
  await chooseStatus("T-KQ1", "Duplicate");
  const input = screen.getByRole("textbox", {
    name: "Canonical ticket reference",
  });
  fireEvent.change(input, { target: { value: "T-KQ2" } });
  fireEvent.keyDown(input, { key: "Enter" });
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Mark duplicate" }));
  await settle();
  expect(screen.getByText(/The result couldn't be confirmed/)).toBeTruthy();
  const todo = screen.getByRole("region", {
    name: "Todo column",
    hidden: true,
  });
  expect(within(todo).queryByText("Ticket 1")).toBeNull();
  const duplicate = screen.getByRole("region", {
    name: "Duplicate column",
    hidden: true,
  });
  expect(within(duplicate).getByText("Ticket 1")).toBeTruthy();
});

test("a failed source-column refresh cannot keep a reconciled ticket in its previous status", async () => {
  writeOverride = async () => {
    saved[0] = ticket(1, "Done");
    readOverride = (filter) =>
      filter.status === "Todo" ? Promise.reject(new Error("Read busy")) : null;
    throw new Error("Response lost");
  };
  render(<App />);
  await settle();
  await showBoard();
  await chooseStatus("T-KQ1", "Done");
  expect(
    within(screen.getByRole("region", { name: "Todo column" })).queryByRole(
      "button",
      { name: /T-KQ1.*Ticket 1/ },
    ),
  ).toBeNull();
  expect(
    within(screen.getByRole("region", { name: "Done column" })).getByRole(
      "button",
      { name: /T-KQ1.*Ticket 1/ },
    ),
  ).toBeTruthy();
});

test("a duplicate save stays protected until its reviewed request finishes", async () => {
  const fallback = bridge.invoke.getMockImplementation()!;
  let finish: ((value: Ticket) => void) | undefined;
  bridge.invoke.mockImplementation(async (command, args) => {
    if (command === "preview_duplicate_dependencies")
      return {
        source: "T-KQ1",
        canonical: "T-KQ2",
        mode: "duplicate",
        edges: [],
        waiting: [],
        replacement_issues: [],
      };
    if (command === "mark_duplicate_reviewed")
      return new Promise<Ticket>((resolve) => {
        finish = resolve;
      });
    return fallback(command, args);
  });
  render(<App />);
  await settle();
  await showBoard();
  await chooseStatus("T-KQ1", "Duplicate");
  const input = screen.getByRole("textbox", {
    name: "Canonical ticket reference",
  });
  fireEvent.change(input, { target: { value: "T-KQ2" } });
  fireEvent.keyDown(input, { key: "Enter" });
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Mark duplicate" }));
  await settle();
  expect(screen.getByRole("button", { name: "Cancel" })).toHaveProperty(
    "disabled",
    true,
  );
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
  await settle();
  expect(screen.getByRole("dialog")).toBeTruthy();
  await act(async () => {
    saved[0] = { ...ticket(1, "Duplicate"), duplicate_of: "T-KQ2" };
    finish?.(saved[0]);
  });
  await settle(20);
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByText("Moved T-KQ1 to Duplicate")).toBeTruthy();
  expect(document.activeElement).toBe(
    screen.getByRole("button", {
      name: /^Change status of T-KQ1, current status:/,
    }),
  );
});

test("switching layouts preserves a pending card request and its protection", async () => {
  let finish: ((value: Ticket[]) => void) | undefined;
  writeOverride = () =>
    new Promise((resolve) => {
      finish = resolve;
    });
  render(<App />);
  await settle();
  await showBoard();
  await chooseStatus("T-KQ1", "Done");
  chooseLayout("List");
  await settle();
  await showBoard();
  expect(
    screen.getByRole("button", {
      name: /^Change status of T-KQ1, current status:/,
    }),
  ).toHaveProperty("disabled", true);
  expect(screen.getByText("Saving…")).toBeTruthy();
  await act(async () => {
    saved[0] = ticket(1, "Done");
    finish?.([saved[0]]);
  });
  await settle();
  expect(screen.getByText("Moved T-KQ1 to Done")).toBeTruthy();
});

test("a membership response for an old scope cannot announce the wrong filtered outcome", async () => {
  // Every Done read after the write is held, whichever of them is the
  // membership check, and answered only after the scope has changed.
  const held: ((value: unknown) => void)[] = [];
  let release = false;
  writeOverride = async () => {
    saved[0] = ticket(1, "Done");
    readOverride = (filter) =>
      filter.status === "Done" && !release
        ? new Promise((resolve) => {
            held.push(resolve);
          })
        : null;
    return [saved[0]];
  };
  render(<App />);
  await settle();
  await showBoard();
  await chooseStatus("T-KQ1", "Done");
  expect(held.length).toBeGreaterThan(0);
  fireEvent.click(
    screen.getByRole("button", { name: /^Filter by In progress/ }),
  );
  await settle();
  release = true;
  await act(async () => {
    for (const finish of held)
      finish([{ ticket: saved[0], latest_update: null }]);
  });
  await settle();
  expect(
    screen.getByText("Moved T-KQ1 to Done. It no longer matches the filters"),
  ).toBeTruthy();
});

test("a move out of Ready keeps its filters, announces departure and focuses the board", async () => {
  localStorage.setItem(
    "ticketd.preferences",
    JSON.stringify({ ticketLayout: "board" }),
  );
  render(<App />);
  await settle();
  fireEvent.click(screen.getByRole("button", { name: /^Filter by Ready/ }));
  await settle();
  await chooseStatus("T-KQ1", "In progress");
  expect(screen.queryByRole("button", { name: /T-KQ1.*Ticket 1/ })).toBeNull();
  expect(
    screen.getByText(
      "Moved T-KQ1 to In progress. It no longer matches the filters",
    ),
  ).toBeTruthy();
  expect(
    screen.getByRole("heading", { name: "All tickets", level: 1 }),
  ).toBeTruthy();
  expect(
    screen
      .getByRole("button", { name: /^Filter by Ready/ })
      .getAttribute("aria-pressed"),
  ).toBe("true");
  await settle(20);
  expect(document.activeElement?.closest(".ticket-list")).toBeTruthy();
});

test("a move out of Ready stays out if the destination refresh fails", async () => {
  localStorage.setItem(
    "ticketd.preferences",
    JSON.stringify({ ticketLayout: "board" }),
  );
  render(<App />);
  await settle();
  fireEvent.click(screen.getByRole("button", { name: /^Filter by Ready/ }));
  await settle();
  let reads = 0;
  readOverride = (filter) =>
    filter.status === "Done" && reads++ === 0
      ? Promise.reject(new Error("Done read failed"))
      : null;

  await chooseStatus("T-KQ1", "Done");

  const done = within(screen.getByRole("region", { name: "Done column" }));
  expect(done.queryByRole("button", { name: /T-KQ1.*Ticket 1/ })).toBeNull();
  expect(done.getByLabelText("0 matching tickets")).toBeTruthy();
  expect(
    screen.getByText("Moved T-KQ1 to Done. It no longer matches the filters"),
  ).toBeTruthy();
  readOverride = null;
  fireEvent.click(done.getByRole("button", { name: "Retry" }));
  await settle();
  expect(done.queryByRole("button", { name: /T-KQ1.*Ticket 1/ })).toBeNull();
  expect(done.queryByRole("button", { name: "Retry" })).toBeNull();
});

test("a card status action changes only that ticket and leaves the selected detail draft intact", async () => {
  saved = [
    {
      ...ticket(1),
      children: [{ reference: "T-KQ3", title: "Ticket 3", trashed: false }],
    },
    ticket(2, "In review"),
    {
      ...ticket(3),
      parent: { reference: "T-KQ1", title: "Ticket 1", trashed: false },
    },
  ];
  render(<App />);
  await settle();
  fireEvent.click(screen.getByRole("button", { name: /T-KQ2.*Ticket 2/ }));
  await settle();
  fireEvent.change(screen.getByRole("textbox", { name: "Title" }), {
    target: { value: "Keep my draft" },
  });
  await showBoard();
  const action = screen.getByRole("button", {
    name: /^Change status of T-KQ1, current status:/,
  });
  fireEvent.keyDown(action, { key: "Enter" });
  await settle();
  fireEvent.click(screen.getByRole("menuitemradio", { name: "In progress" }));
  await settle();
  expect(
    within(
      screen.getByRole("region", { name: "In progress column" }),
    ).getByRole("button", { name: /T-KQ1.*Ticket 1/ }),
  ).toBeTruthy();
  expect(
    within(screen.getByRole("region", { name: "Todo column" })).getByRole(
      "button",
      { name: /T-KQ3.*Ticket 3/ },
    ),
  ).toBeTruthy();
  expect(screen.getByText("Moved T-KQ1 to In progress")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Open ticket" }));
  await settle();
  expect(screen.getByRole("textbox", { name: "Title" })).toHaveProperty(
    "value",
    "Keep my draft",
  );
  expect(bridge.invoke).toHaveBeenCalledWith("change_ticket", {
    reference: "T-KQ1",
    patch: { status: "In progress", expected_status: "Todo" },
    requestId: expect.any(String),
  });
});

test("List is the default and Board keeps all six columns, including empty statuses", async () => {
  render(<App />);
  await settle();
  expect(layoutRadio("List").getAttribute("aria-checked")).toBe("true");
  await showBoard();
  const board = screen.getByRole("region", { name: "Ticket status board" });
  expect(
    within(board)
      .getAllByRole("heading")
      .map((item) => item.textContent),
  ).toEqual(["Todo", "In progress", "In review", "Done"]);
  // Canceled and Duplicate fold to 40px headers that open them (S5).
  fireEvent.click(screen.getByRole("button", { name: /^Show Canceled/ }));
  expect(within(board).getByRole("heading", { name: "Canceled" })).toBeTruthy();
  expect(screen.getByRole("button", { name: /^Show Duplicate/ })).toBeTruthy();
  expect(
    within(screen.getByRole("region", { name: "Todo column" })).getByRole(
      "button",
      { name: /T-KQ1.*Ticket 1/ },
    ),
  ).toBeTruthy();
  expect(
    within(screen.getByRole("region", { name: "In review column" })).getByRole(
      "button",
      { name: /T-KQ2.*Ticket 2/ },
    ),
  ).toBeTruthy();
  expect(
    within(screen.getByRole("region", { name: "Done column" })).getByText(
      "No tickets",
    ),
  ).toBeTruthy();
  // One muted line; Add lives in the column header (BD-06).
  expect(
    within(screen.getByRole("region", { name: "Done column" })).getByRole(
      "button",
      { name: "Add Done ticket" },
    ),
  ).toBeTruthy();
  // The footer note shows only while filters narrow the columns (BD-04).
  expect(screen.queryByText("Counts reflect current filters.")).toBeNull();
});

test("switching between List and Board animates only the open ticket", async () => {
  const style = document.documentElement.style;
  style.setProperty("--spring-travel-t", "1s");
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(
    function (this: HTMLElement) {
      const size = this.matches(
        "button[data-ticket-reference], button[data-board-reference]",
      )
        ? 100
        : 600;
      const x = this.hasAttribute("data-board-reference") ? 80 : 20;
      return DOMRect.fromRect({ x, y: 20, width: size, height: size });
    },
  );
  try {
    render(<App />);
    await settle();
    fireEvent.click(screen.getByRole("button", { name: /T-KQ1.*Ticket 1/ }));
    await settle();
    await showBoard();
    const flights = () =>
      [...document.querySelectorAll("[data-board-flight]")].map((element) =>
        element.getAttribute("data-board-flight"),
      );
    expect(flights()).toEqual(["T-KQ1"]);
    expect(
      within(screen.getByRole("region", { name: "Ticket status board" }))
        .getByRole("button", { name: /T-KQ1.*Ticket 1/ })
        .getAttribute("aria-pressed"),
    ).toBe("true");
    await settle(1100);
    expect(flights()).toEqual([]);
    chooseLayout("List");
    await settle();
    expect(flights()).toEqual(["T-KQ1"]);
    expect(
      screen
        .getByRole("button", { name: /T-KQ1.*Ticket 1/ })
        .getAttribute("aria-pressed"),
    ).toBe("true");
  } finally {
    style.removeProperty("--spring-travel-t");
  }
});

test("each status loads a bounded page with accurate totals and its own Load more", async () => {
  saved = [
    ...Array.from({ length: 128 }, (_, i) => ticket(i + 1, "In progress")),
    ticket(129),
    ticket(130, "Done"),
  ];
  render(<App />);
  await settle();
  await showBoard();
  const progress = within(
    screen.getByRole("region", { name: "In progress column" }),
  );
  // The total is in the column header; the pager names the next page (P17).
  expect(progress.getAllByRole("button", { name: /^T-KQ\d+/ })).toHaveLength(
    50,
  );
  expect(
    progress.getByRole("button", { name: "Show 50 more In progress" }),
  ).toBeTruthy();
  expect(
    within(screen.getByRole("region", { name: "Todo column" })).getByRole(
      "button",
      { name: /T-KQ129.*Ticket 129/ },
    ),
  ).toBeTruthy();
  expect(
    within(screen.getByRole("region", { name: "Done column" })).getByRole(
      "button",
      { name: /T-KQ130.*Ticket 130/ },
    ),
  ).toBeTruthy();
  fireEvent.click(
    progress.getByRole("button", { name: /^Show \d+ more In progress$/ }),
  );
  await settle();
  expect(progress.getAllByRole("button", { name: /^T-KQ\d+/ })).toHaveLength(
    100,
  );
  expect(
    progress.getByRole("button", { name: "Show 28 more In progress" }),
  ).toBeTruthy();
  fireEvent.click(
    progress.getByRole("button", { name: /^Show \d+ more In progress$/ }),
  );
  await settle();
  expect(progress.getAllByRole("button", { name: /^T-KQ\d+/ })).toHaveLength(
    128,
  );
  expect(
    progress.queryByRole("button", { name: /^Show \d+ more In progress$/ }),
  ).toBeNull();
});

test.each([50, 100])(
  "a Board column stops at the end of exactly %i matching cards",
  async (size) => {
    saved = Array.from({ length: size }, (_, index) => ticket(index + 1));
    localStorage.setItem(
      "ticketd.preferences",
      JSON.stringify({ ticketLayout: "board" }),
    );
    render(<App />);
    await settle();

    const todo = within(screen.getByRole("region", { name: "Todo column" }));
    if (size > 50) {
      fireEvent.click(todo.getByRole("button", { name: "Show 50 more Todo" }));
      await settle();
    }
    expect(todo.getAllByRole("button", { name: /^T-KQ\d+/ })).toHaveLength(
      size,
    );
    expect(
      todo.queryByRole("button", { name: /^Show .*more Todo$/ }),
    ).toBeNull();
  },
);

test("a column pages after its grouped count fails and keeps all cards on Retry", async () => {
  saved = Array.from({ length: 51 }, (_, index) => ticket(index + 1));
  countOverride = () => Promise.reject(new Error("count unavailable"));
  localStorage.setItem(
    "ticketd.preferences",
    JSON.stringify({ ticketLayout: "board" }),
  );
  render(<App />);
  await settle();

  const todo = within(screen.getByRole("region", { name: "Todo column" }));
  const cards = () => todo.getAllByRole("button", { name: /^T-KQ\d+/ });
  expect(cards()).toHaveLength(50);
  fireEvent.click(todo.getByRole("button", { name: "Show more Todo" }));
  await settle();
  expect(cards()).toHaveLength(51);
  expect(todo.queryByRole("button", { name: /^Show .*more Todo$/ })).toBeNull();

  expect(screen.getByText("Couldn’t load Board totals.")).toBeTruthy();
  expect(screen.queryByText(/Couldn't load Todo tickets/)).toBeNull();
  countOverride = null;
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await settle();
  expect(cards()).toHaveLength(51);
  expect(todo.getByLabelText("51 matching tickets")).toBeTruthy();
});

test("a compact Board page shows blockers and external duplicates without reading details", async () => {
  saved = [
    {
      ...ticket(54, "Duplicate"),
      source: external({
        state: { category: "duplicate", name: "Duplicate" },
        status_choices: ["Duplicate"],
        duplicate_target: {
          kind: "external",
          identity: { provider: "github", id: "7" },
          locator: "sample/repo#7",
          display: "sample/repo#7",
        },
      }),
    },
    ...Array.from({ length: 49 }, (_, index) => ticket(53 - index)),
    {
      ...ticket(3),
      availability: "Blocked",
      prerequisites: [
        {
          reference: "T-KQ54",
          title: "Ticket 54",
          status: "Duplicate",
          trashed: false,
          unresolved: true,
        },
      ],
    },
    ticket(2),
  ];
  localStorage.setItem(
    "ticketd.preferences",
    JSON.stringify({ ticketLayout: "board" }),
  );
  render(<App />);
  await settle();
  const region = (status: string) =>
    screen.getByRole("region", { name: `${status} column` });
  const column = (status: string) => within(region(status));
  const card = (status: string, reference: string) =>
    column(status).getByRole("button", {
      name: new RegExp(`${reference}\\b.*Ticket`),
    });
  const order = (status: string) =>
    Array.from(
      region(status).querySelectorAll("[data-board-reference]"),
      (item) => item.getAttribute("data-board-reference"),
    );

  expect(column("Duplicate").queryByText("Ticket 54")).toBeNull();
  expect(
    bridge.request.mock.calls.filter(([command]) => command === "show_ticket"),
  ).toEqual([]);
  fireEvent.click(
    column("Duplicate").getByRole("button", { name: /^Show Duplicate/ }),
  );
  await settle();
  expect(
    within(card("Duplicate", "T-KQ54")).getByText("Duplicate of sample/repo#7"),
  ).toBeTruthy();

  expect(column("Todo").queryByText("Ticket 2")).toBeNull();
  fireEvent.click(
    column("Todo").getByRole("button", { name: "Show 1 more Todo" }),
  );
  await settle();
  expect(
    within(card("Todo", "T-KQ3")).getByText("Blocked by T-KQ54"),
  ).toBeTruthy();
  expect(order("Todo").slice(-2)).toEqual(["T-KQ3", "T-KQ2"]);
  const listReads = () =>
    bridge.request.mock.calls.filter(
      ([command]) =>
        command === "find_ticket_rows" ||
        command === "find_tickets_with_updates",
    );
  expect(listReads().at(-1)).toEqual([
    "find_ticket_rows",
    {
      withContinuation: true,
      filter: expect.objectContaining({
        status: "Todo",
        limit: 50,
        offset: 50,
      }),
    },
  ]);
  expect(listReads().every(([command]) => command === "find_ticket_rows")).toBe(
    true,
  );
  expect(bridge.request).not.toHaveBeenCalledWith(
    "show_ticket",
    expect.anything(),
  );
});

test("an obsolete Load more response cannot put tickets back into a different scope", async () => {
  saved = [
    ...Array.from({ length: 55 }, (_, i) => ticket(i + 1)),
    ticket(56, "In progress"),
  ];
  render(<App />);
  await settle();
  await showBoard();
  let finish: ((value: unknown) => void) | undefined;
  readOverride = (filter) =>
    filter.status === "Todo" && filter.offset === 50
      ? new Promise((resolve) => {
          finish = resolve;
        })
      : null;
  fireEvent.click(screen.getByRole("button", { name: /^Show \d+ more Todo$/ }));
  await settle();
  expect(finish).toBeTypeOf("function");
  fireEvent.click(
    screen.getByRole("button", { name: /^Filter by In progress/ }),
  );
  await settle();
  await act(async () => {
    finish?.(
      saved.slice(50, 55).map((ticket) => ({ ticket, latest_update: null })),
    );
  });
  expect(
    within(screen.getByRole("region", { name: "Todo column" })).queryByRole(
      "button",
      { name: /^T-KQd+/ },
    ),
  ).toBeNull();
  expect(
    screen.getByRole("button", { name: /T-KQ56.*Ticket 56/ }),
  ).toBeTruthy();
});

test("workspace changes reconcile cards, counts and selected detail while a failed column refresh preserves saved cards", async () => {
  render(<App />);
  await settle();
  await showBoard();
  fireEvent.click(screen.getByRole("button", { name: /T-KQ1.*Ticket 1/ }));
  await settle();
  saved = [
    { ...ticket(1), title: "Updated elsewhere" },
    ticket(2, "Done"),
    ticket(3, "In progress"),
  ];
  readOverride = (filter) =>
    filter.status === "Todo"
      ? Promise.reject(new Error("Database busy"))
      : null;
  change++;
  await settle(2000);
  const todo = within(screen.getByRole("region", { name: "Todo column" }));
  expect(todo.getByRole("button", { name: /T-KQ1.*Ticket 1/ })).toBeTruthy();
  expect(todo.getByText(/Showing the saved tickets/)).toBeTruthy();
  expect(
    screen.getByRole("heading", { name: "Updated elsewhere", level: 1 }),
  ).toBeTruthy();
  expect(
    within(screen.getByRole("region", { name: "Done column" })).getByRole(
      "button",
      { name: /T-KQ2.*Ticket 2/ },
    ),
  ).toBeTruthy();
  expect(
    within(
      screen.getByRole("region", { name: "In progress column" }),
    ).getByLabelText("1 matching tickets"),
  ).toBeTruthy();
  readOverride = null;
  fireEvent.click(todo.getByRole("button", { name: "Retry" }));
  await settle();
  expect(
    todo.getByRole("button", { name: /T-KQ1.*Updated elsewhere/ }),
  ).toBeTruthy();
  expect(todo.queryByText(/Showing the saved tickets/)).toBeNull();
});

test("a card outside the List page opens existing detail, preserves its draft across layouts, and restores focus", async () => {
  saved = [
    ...Array.from({ length: 55 }, (_, i) => ticket(i + 1, "In progress")),
    ticket(56),
  ];
  render(<App />);
  await settle();
  await showBoard();
  const card = screen.getByRole("button", { name: /T-KQ56.*Ticket 56/ });
  const board = screen.getByRole("region", { name: "Ticket status board" });
  board.scrollLeft = 320;
  card.focus();
  fireEvent.click(card);
  await settle();
  expect(
    screen.getByRole("heading", { name: "Ticket 56", level: 1 }),
  ).toBeTruthy();
  expect(screen.queryByText(/outside the current results/i)).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Open ticket" }));
  await settle();
  fireEvent.change(screen.getByRole("textbox", { name: "Title" }), {
    target: { value: "Unpublished draft" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Show beside the list" }));
  await settle();
  chooseLayout("List");
  await settle();
  await showBoard();
  fireEvent.click(screen.getByRole("button", { name: "Open ticket" }));
  await settle();
  expect(screen.getByRole("textbox", { name: "Title" })).toHaveProperty(
    "value",
    "Unpublished draft",
  );
  fireEvent.click(screen.getByRole("button", { name: "Close ticket details" }));
  await settle();
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: /T-KQ56.*Ticket 56/ }),
  );
  expect(
    screen.getByRole("region", { name: "Ticket status board" }).scrollLeft,
  ).toBe(320);
});

test("closing a ticket followed within Board details returns to its card", async () => {
  saved = [{ ...ticket(1), body: "See T-KQ2." }, ticket(2)];
  render(<App />);
  await settle();
  await showBoard();
  fireEvent.click(screen.getByRole("button", { name: /T-KQ1.*Ticket 1/ }));
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "T-KQ2" }));
  await settle();
  expect(
    screen.getByRole("heading", { name: "Ticket 2", level: 1 }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Close ticket details" }));
  await settle();
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: /T-KQ2.*Ticket 2/ }),
  );
});

test("layout preference survives navigation and restart while status filters remain visible", async () => {
  saved = [ticket(1), ticket(2, "Done")];
  const first = render(<App />);
  await settle();
  await chooseFilter("Status", "Done");
  await settle();
  await settle();
  await showBoard();
  expect(
    screen.getByRole("button", { name: "Remove Status filter" }),
  ).toBeTruthy();
  expect(
    within(screen.getByRole("region", { name: "Todo column" })).queryByRole(
      "button",
      { name: /T-KQ1.*Ticket 1/ },
    ),
  ).toBeNull();
  expect(
    within(screen.getByRole("region", { name: "Done column" })).getByRole(
      "button",
      { name: /T-KQ2.*Ticket 2/ },
    ),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: /^Filter by Ready/ }));
  await settle();
  expect(layoutRadio("Board").getAttribute("aria-checked")).toBe("true");
  const appliedStatus = screen.getByRole("button", {
    name: "Remove Status filter",
  });
  expect(appliedStatus).toBeTruthy();
  fireEvent.click(appliedStatus);
  await settle();
  expect(
    screen
      .getByRole("button", { name: /^Filter by Ready/ })
      .getAttribute("aria-pressed"),
  ).toBe("true");
  expect(
    within(screen.getByRole("region", { name: "Todo column" })).getByRole(
      "button",
      { name: /T-KQ1.*Ticket 1/ },
    ),
  ).toBeTruthy();
  expect(
    within(screen.getByRole("region", { name: "Done column" })).queryByRole(
      "button",
      { name: /T-KQ2.*Ticket 2/ },
    ),
  ).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Inbox" }));
  await settle();
  expect(screen.queryByRole("button", { name: /^Display/ })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "All tickets" }));
  await settle();
  expect(layoutRadio("Board").getAttribute("aria-checked")).toBe("true");
  first.unmount();
  render(<App />);
  await settle();
  expect(layoutRadio("Board").getAttribute("aria-checked")).toBe("true");
});

test("cards retain source, project, Plan and core readiness context; project and No project scopes reuse the board", async () => {
  const blocked = {
    ...ticket(1),
    availability: "Blocked",
    project_id: "project",
    plan_id: "plan",
    prerequisites: [
      {
        reference: "T-KQ4",
        title: "Review pending",
        status: "In review",
        trashed: false,
        unresolved: true,
      },
    ],
  };
  const child = {
    ...ticket(3),
    parent: { reference: "T-KQ1", title: "Parent outcome", trashed: false },
  };
  const unavailable = {
    ...ticket(5),
    source: {
      provider: "github",
      provider_name: "GitHub",
      place: "sample/repo",
      number: "#98",
      id: "98",
      locator: "sample/repo#98",
      display: "sample/repo#98",
      url: "https://github.com/sample/repo/issues/98",
      origin: "imported" as const,
      ownership: "external" as const,
      state: { category: "open" as const, name: "Open" },
      closure_unrecognized: false,
      last_refreshed_at: null,
      last_attempt_at: null,
      last_error: null,
      content_locked: true,
      status_locked: false,
      status_choices: [
        "Todo" as const,
        "In progress" as const,
        "In review" as const,
      ],
      duplicate_target: null,
      unavailable: {
        code: "missing",
        message: "Not found",
        since: "2026-11-06T00:00:00Z",
      },
    },
  };
  saved = [
    blocked,
    { ...ticket(2, "In progress"), availability: "Ready" },
    child,
    ticket(4, "In review"),
    unavailable,
  ];
  render(<App />);
  await settle();
  await showBoard();
  const card = screen.getByRole("button", { name: /T-KQ1.*Ticket 1/ });
  expect(within(card).getByText("Blocked by T-KQ4")).toBeTruthy();
  // One context item, as on a list row (BD-07): the Plan before the project.
  expect(within(card).getByText("Release plan")).toBeTruthy();
  expect(within(card).queryByText("Sample project")).toBeNull();
  expect(
    within(screen.getByRole("button", { name: /T-KQ2.*Ticket 2/ })).queryByText(
      "Ready",
    ),
  ).toBeNull();
  expect(
    within(screen.getByRole("button", { name: /T-KQ3.*Ticket 3/ })).getByText(
      "Subticket of T-KQ1",
    ),
  ).toBeTruthy();
  const sourceCard = screen.getByRole("button", { name: /T-KQ5.*Ticket 5/ });
  expect(within(sourceCard).getByText("Source unavailable")).toBeTruthy();
  expect(within(sourceCard).getByText(/Owned by GitHub/)).toBeTruthy();
  expect(within(sourceCard).queryByText("Ready")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Sample project" }));
  await settle();
  expect(screen.getByRole("button", { name: /T-KQ1.*Ticket 1/ })).toBeTruthy();
  expect(screen.queryByRole("button", { name: /T-KQ3.*Ticket 3/ })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "No project" }));
  await settle();
  expect(screen.queryByRole("button", { name: /T-KQ1.*Ticket 1/ })).toBeNull();
  expect(screen.getByRole("button", { name: /T-KQ3.*Ticket 3/ })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Release plan" }));
  await settle();
  // A Plan takes its layout from its header; More opens Display for Rows.
  fireEvent.keyDown(screen.getByRole("button", { name: "Plan actions" }), {
    key: "Enter",
  });
  await settle();
  fireEvent.click(
    screen.getByRole("menuitem", { name: "Filter and display…" }),
  );
  await settle();
  fireEvent.click(screen.getByRole("button", { name: /^Display/ }));
  expect(screen.getByRole("radiogroup", { name: "Rows" })).toBeTruthy();
  expect(screen.queryByRole("radiogroup", { name: "Layout" })).toBeNull();
});

test("a board card says Needs review in place of its readiness", async () => {
  const defaults = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(async (command: string, args?: unknown) =>
    command === "sync_conflicts"
      ? [
          {
            kind: "ticket",
            id: "1",
            reference: "T-KQ1",
            title: "Ticket 1",
            fields: ["status"],
            detected_at: "2026-11-11T18:41:00Z",
            read: false,
          },
        ]
      : defaults(command, args),
  );
  saved = [ticket(1), ticket(3)];
  render(<App />);
  await settle();
  await showBoard();
  const card = (reference: string) =>
    document.querySelector(`[data-board-reference="${reference}"]`);
  expect(card("T-KQ1")?.textContent).toContain("Needs review");
  expect(card("T-KQ1")?.textContent).not.toContain("Ready");
  // Ready is the Todo column's norm, so a card flags only Blocked.
  expect(card("T-KQ3")?.textContent).not.toContain("Ready");
  expect(card("T-KQ3")?.textContent).not.toContain("Needs review");
});

test("board cards and their status actions announce the current status once", async () => {
  render(<App />);
  await settle();
  await showBoard();
  expect(
    screen.getByRole("button", { name: "T-KQ2 In review Ticket 2 No project" }),
  ).toBeTruthy();
  const trigger = screen.getByRole("button", {
    name: "Change status of T-KQ2, current status: In review",
  });
  trigger.focus();
  fireEvent.keyDown(trigger, { key: "Enter" });
  await settle();
  expect(screen.getByRole("menuitemradio", { name: "In review" })).toBeTruthy();
  expect(within(screen.getByRole("menu")).queryByRole("img")).toBeNull();
  fireEvent.click(screen.getByRole("menuitemradio", { name: "Done" }));
  await settle(20);
  expect(
    screen.getByRole("button", { name: "T-KQ2 Done Ticket 2 No project" }),
  ).toBeTruthy();
  expect(
    screen.getByRole("button", {
      name: "Change status of T-KQ2, current status: Done",
    }),
  ).toBeTruthy();
});

test("a folded destination stays folded through a deferred save, preserves the measured slot and unfolds only after confirmation", async () => {
  let resolve!: () => void;
  writeOverride = async ({ status }) => {
    await new Promise<void>((done) => {
      resolve = done;
    });
    saved[0] = ticket(1, status);
    return [saved[0]];
  };
  render(<App />);
  await settle();
  await showBoard();
  boardGeometry();
  const container = document.querySelector<HTMLElement>(
    '[data-ticket-reference="T-KQ1"]',
  )!;
  vi.spyOn(container, "getBoundingClientRect").mockReturnValue(
    new DOMRect(0, 0, 240, 126),
  );
  startDrag();
  movePointer(1200);
  const canceled = screen.getByRole("region", { name: "Canceled column" });
  expect(canceled.hasAttribute("data-folded")).toBe(true);
  releasePointer(1200);
  await settle();
  expect(canceled.hasAttribute("data-folded")).toBe(true);
  expect(within(canceled).getByText("Saving…")).toBeTruthy();
  expect(
    document.querySelector<HTMLElement>("[data-board-slot]")?.style.height,
  ).toBe("126px");
  resolve();
  await settle();
  expect(canceled.hasAttribute("data-folded")).toBe(false);
  await settle(160);
  expect(document.querySelector("[data-board-slot]")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  await settle();
  resolve();
  await settle();
  expect(
    within(screen.getByRole("region", { name: "Todo column" })).getByText(
      "Ticket 1",
    ),
  ).toBeTruthy();
});

test("board arrows reach adjacent cards and S opens the shared status drill for the focused card", async () => {
  saved.push(ticket(3));
  render(<App />);
  await settle();
  await showBoard();
  const first = screen.getByRole("button", { name: /T-KQ1.*Ticket 1/ });
  first.focus();
  fireEvent.keyDown(first, { key: "ArrowDown" });
  expect(document.activeElement?.textContent).toContain("T-KQ3");
  fireEvent.keyDown(document.activeElement!, { key: "ArrowRight" });
  fireEvent.keyDown(document.activeElement!, { key: "ArrowRight" });
  expect(document.activeElement?.textContent).toContain("T-KQ2");
  fireEvent.keyDown(document.activeElement!, { key: "s" });
  await settle();
  expect(screen.getByRole("dialog")).toBeTruthy();
  expect(screen.getByText("Change status")).toBeTruthy();
  fireEvent.click(screen.getByRole("option", { name: "Done" }));
  await settle();
  expect(
    within(screen.getByRole("region", { name: "Done column" })).getByText(
      "Ticket 2",
    ),
  ).toBeTruthy();
});

test("board card keyboard focus shows both pull request attention reasons", async () => {
  saved.push(ticket(3));
  const invoke = bridge.invoke.getMockImplementation();
  const until = new Date(Date.now() + 60_000).toISOString();
  bridge.invoke.mockImplementation((command, args) =>
    command === "ticket_pull_request_attention"
      ? [
          {
            reference: "T-KQ3",
            checks_failed_until: [until],
            changes_requested_until: [until, until],
          },
        ]
      : invoke?.(command, args),
  );
  render(<App />);
  await settle();
  await showBoard();
  const description =
    "Checks failed on 1 pull request. Changes requested on 2 pull requests.";
  const first = screen.getByRole("button", { name: /T-KQ1.*Ticket 1/ });
  const affected = screen.getByRole("button", { name: /T-KQ3.*Ticket 3/ });
  expect(affected.getAttribute("aria-description")).toBe(description);
  act(() => first.focus());
  fireEvent.keyDown(first, { key: "ArrowDown" });
  await settle();
  expect(document.activeElement).toBe(affected);
  expect(screen.getByRole("tooltip").textContent).toBe(description);
  fireEvent.keyDown(affected, { key: "ArrowUp" });
  await settle();
  expect(document.activeElement).toBe(first);
  expect(screen.queryByRole("tooltip")).toBeNull();
});

test("opening a folded column marks it to reveal and scrolls it into view; folding marks it to fade", async () => {
  const scroll = vi.spyOn(Element.prototype, "scrollIntoView");
  render(<App />);
  await settle();
  await showBoard();
  const canceled = screen.getByRole("region", { name: "Canceled column" });
  expect(canceled.getAttribute("data-reveal")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: /^Show Canceled/ }));
  expect(canceled.getAttribute("data-reveal")).toBe("open");
  expect(canceled.hasAttribute("data-folded")).toBe(false);
  await settle();
  expect(scroll).toHaveBeenCalledWith(
    expect.objectContaining({ inline: "nearest" }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Fold Canceled" }));
  expect(canceled.getAttribute("data-reveal")).toBe("fold");
  expect(canceled.hasAttribute("data-folded")).toBe(true);
});

test("column counts are Counts, so the shared Count owns their crossfade", async () => {
  render(<App />);
  await settle();
  await showBoard();
  const todo = screen.getByRole("region", { name: "Todo column" });
  const count = within(todo).getByLabelText("1 matching tickets");
  expect(count.getAttribute("data-slot")).toBe("count");
});

test("hovering or focusing a blocked card identifies its prerequisite in a folded column", async () => {
  const prerequisite = ticket(2, "In progress");
  saved = [
    {
      ...ticket(1),
      availability: "Blocked",
      prerequisites: [{ ...prerequisite, unresolved: true }],
    },
    prerequisite,
  ];
  render(<App />);
  await settle();
  await showBoard();
  fireEvent.click(screen.getByRole("button", { name: "Fold In progress" }));
  await settle();
  const blocked = screen.getByRole("button", { name: /T-KQ1.*Ticket 1/ });
  const folded = () =>
    within(screen.getByRole("region", { name: "In progress column" }));

  fireEvent.pointerEnter(blocked, { pointerType: "mouse" });
  expect(folded().getByText("T-KQ2")).toBeTruthy();
  fireEvent.pointerLeave(blocked, { pointerType: "mouse" });
  expect(folded().queryByText("T-KQ2")).toBeNull();

  act(() => blocked.focus());
  expect(folded().getByText("T-KQ2")).toBeTruthy();
  fireEvent.keyDown(blocked, { key: "Escape" });
  expect(folded().queryByText("T-KQ2")).toBeNull();

  const unfold = folded().getByRole("button", { name: /^Show In progress/ });
  act(() => unfold.focus());
  fireEvent.click(unfold);
  await settle();
  act(() => blocked.focus());
  const target = folded().getByRole("button", { name: /T-KQ2.*Ticket 2/ });
  expect(target.getAttribute("aria-description")).toContain(
    "Prerequisite for T-KQ1",
  );
  expect(document.activeElement).toBe(blocked);
});

test("a Plan name highlights its cards across columns and Escape clears the highlight", async () => {
  saved = [
    { ...ticket(1), plan_id: "plan" },
    { ...ticket(2, "In review"), plan_id: "plan" },
    ticket(3),
  ];
  render(<App />);
  await settle();
  await showBoard();
  const plan = within(
    screen.getByRole("region", { name: "Todo column" }),
  ).getByRole("button", {
    name: "Highlight Release plan tickets",
  });
  const match = screen.getByRole("button", { name: /T-KQ2.*Ticket 2/ });
  const other = screen.getByRole("button", { name: /T-KQ3.*Ticket 3/ });

  fireEvent.pointerEnter(plan, { pointerType: "mouse" });
  expect(match.getAttribute("aria-description")).toContain("In Release plan");
  expect(other.getAttribute("aria-description")).toBeNull();
  fireEvent.pointerLeave(plan, { pointerType: "mouse" });
  expect(match.getAttribute("aria-description")).toBeNull();

  act(() => plan.focus());
  expect(match.getAttribute("aria-description")).toContain("In Release plan");
  fireEvent.keyDown(plan, { key: "Escape" });
  expect(match.getAttribute("aria-description")).toBeNull();
  expect(document.activeElement).toBe(plan);
});

test("Unlocks pairs a prerequisite outside the Board with its dependent and names remaining blockers", async () => {
  saved = [
    {
      ...ticket(1),
      availability: "Blocked",
      prerequisites: [
        { ...ticket(2, "In progress"), unresolved: true },
        { ...ticket(3, "In review"), unresolved: true },
      ],
    },
  ];
  render(<App />);
  await settle();
  await showBoard();

  const trigger = screen.getByRole("button", { name: "Unlocks" });
  const filters = screen.getByRole("button", { name: "Filters" });
  const header = screen
    .getByRole("heading", { name: "All tickets" })
    .closest("header")!;
  const actions = within(header).getAllByRole("button");
  expect(actions[actions.indexOf(trigger) + 1]).toBe(filters);
  act(() => trigger.focus());
  fireEvent.click(trigger);
  const popover = screen.getByRole("dialog", {
    name: "What this work unlocks",
  });
  expect(
    within(popover).getByRole("button", {
      name: /T-KQ2.*Outside this view.*Ticket 2/,
    }),
  ).toBeTruthy();
  expect(
    within(popover).getByRole("button", {
      name: /T-KQ1.*1 other prerequisite remains.*Ticket 1/,
    }),
  ).toBeTruthy();
  fireEvent.keyDown(popover, { key: "Escape" });
  await settle();
  expect(
    screen.queryByRole("dialog", { name: "What this work unlocks" }),
  ).toBeNull();
  expect(document.activeElement).toBe(trigger);
});

async function springReadsPerPointerMove(cards: number) {
  saved = Array.from({ length: cards }, (_, index) => ticket(index + 1));
  render(<App />);
  await settle();
  await showBoard();
  boardGeometry();
  startDrag();
  movePointer(150);
  vi.mocked(spring).mockClear();
  movePointer(160);
  const reads = vi.mocked(spring).mock.calls.length;
  releasePointer(160);
  cleanup();
  return reads;
}

test("a pointer move during a drag reads the spring once, however many cards the board holds", async () => {
  const one = await springReadsPerPointerMove(1);
  const many = await springReadsPerPointerMove(8);
  expect(many).toBe(one);
});

test("opening a folded column glides the columns to its right", async () => {
  // Motion reads the real animation frame, so this test runs on real timers
  // and a clock it owns.
  vi.useRealTimers();
  const clock = freezeMotionClock();
  const restore = applyTokens(rootTokens);
  render(
    <MotionProvider>
      <App />
    </MotionProvider>,
  );
  await frames(8);
  chooseLayout("Board");
  await frames(8);
  const board = screen.getByRole("region", { name: "Ticket status board" });
  const sections = within(board).getAllByRole("region");
  const canceled = screen.getByRole("region", { name: "Canceled column" });
  const duplicate = screen.getByRole("region", { name: "Duplicate column" });
  // Columns are 280px wide; a folded one is 40px, so what follows it moves 240.
  for (const [index, section] of sections.entries())
    vi.spyOn(section, "getBoundingClientRect").mockImplementation(
      () =>
        new DOMRect(
          index * 280 -
            (index > sections.indexOf(canceled) &&
            canceled.hasAttribute("data-folded")
              ? 240
              : 0),
          0,
          280,
          600,
        ),
    );
  await clock.advance(3000); // the columns have entered
  expect(duplicate.style.transform).toMatch(/^(none)?$/);
  // Choosing Board took two quick clicks, which hold motion instant for a
  // moment of real time (the input guard); open the column after that.
  await clock.restInput();
  fireEvent.click(screen.getByRole("button", { name: /^Show Canceled/ }));
  await clock.advance(50);
  expect(duplicate.style.transform).toMatch(/translate3d[(]-/);
  await clock.advance(3000);
  expect(duplicate.style.transform).toMatch(/^(none)?$/);
  restore();
  clock.restore();
});

// The Board as the app opens it: the saved layout is Board, so the board is
// mounted in the pane's first Presence render, which skips the entrance of
// everything below it unless the board lifts that (board-motion). These tests
// look at where a motion starts; `board-motion.test` runs one to its end.
async function launchBoard(options: { scrolled?: string[] } = {}) {
  localStorage.setItem(
    "ticketd.preferences",
    JSON.stringify({ ticketLayout: "board" }),
  );
  const restore = applyTokens(rootTokens);
  // Columns are 300px apart and their bodies 300px tall; cards stand 90px
  // apart, or far below the body when their column has scrolled them away.
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(
    function (this: Element) {
      const column = this.closest<HTMLElement>("[data-board-status]");
      const left = column
        ? [...document.querySelectorAll("[data-board-status]")].indexOf(
            column,
          ) * 300
        : 0;
      if (this.classList.contains("board-column-body"))
        return new DOMRect(left, 40, 280, 300);
      if (!column || !this.hasAttribute("data-ticket-reference"))
        return new DOMRect();
      const place = [
        ...column.querySelectorAll("[data-ticket-reference]"),
      ].indexOf(this);
      const away = options.scrolled?.includes(column.dataset.boardStatus!);
      return new DOMRect(left + 10, away ? 900 : 50 + place * 90, 240, 80);
    },
  );
  render(<App />);
  await settle(200);
  return restore;
}
/** Runs the fake clock in small steps until something is there to see. */
async function until(found: () => unknown) {
  for (let step = 0; step < 60 && !found(); step++) await settle(50);
  expect(found()).toBeTruthy();
}
const container = (reference: string) =>
  document.querySelector<HTMLElement>(
    `.ticket-board [data-ticket-reference="${reference}"]`,
  )!;

test("a card another hand moves flies from its old slot, even when the board opened with the app", async () => {
  const end = await launchBoard();
  saved = [ticket(1, "In progress"), ticket(2, "In review")];
  change++;
  await until(() => document.querySelector("[data-board-flight]"));
  const flight = document.querySelector<HTMLElement>("[data-board-flight]")!;
  expect(flight.dataset.boardFlight).toBe("T-KQ1");
  // In Todo it stood at x 10; in In progress it stands at x 310: it is on its
  // way from the left, not already there.
  expect(flight.style.transform).toMatch(/translateX\(-\d/);
  end();
});

test("a card that arrives while the board is open enters, even when the board opened with the app", async () => {
  const end = await launchBoard();
  saved = [ticket(1), ticket(2, "In review"), ticket(3)];
  change++;
  await until(() => container("T-KQ3"));
  expect(Number(container("T-KQ3").style.opacity)).toBeLessThan(1);
  expect(container("T-KQ3").style.height).not.toMatch(/^(auto)?$/);
  end();
});

test("a card that arrives from a column scrolled out of sight enters instead of flying", async () => {
  const end = await launchBoard({ scrolled: ["Todo"] });
  saved = [ticket(1, "In progress"), ticket(2, "In review")];
  change++;
  await until(() =>
    document.querySelector(
      '[aria-label="In progress column"] [data-ticket-reference="T-KQ1"]',
    ),
  );
  expect(document.querySelector("[data-board-flight]")).toBeNull();
  expect(Number(container("T-KQ1").style.opacity)).toBeLessThan(1);
  // Not again: the next change of columns leaves the card as it is, not
  // mounted anew (which would start its entrance over).
  const card = container("T-KQ1");
  change++;
  saved = [ticket(1, "In progress"), ticket(2, "In review"), ticket(4)];
  await until(() => container("T-KQ4"));
  expect(container("T-KQ1")).toBe(card);
  end();
});

test("a mixed-device card takes its core slot at once and stays there on confirmation", async () => {
  let resolve!: () => void;
  writeOverride = async ({ status }) => {
    await new Promise<void>((done) => {
      resolve = done;
    });
    saved = saved.map((item) =>
      item.reference === "T-ZZ900" ? { ...item, status } : item,
    );
    return [saved.find((item) => item.reference === "T-ZZ900")!];
  };
  // The mock core lists a column in the order saved, so keep it highest first.
  saved = [
    { ...ticket(40, "In review"), reference: "T-AA1" },
    ticket(37, "In review"),
    { ...ticket(36), reference: "T-ZZ900" },
    ticket(34, "In review"),
  ];
  render(<App />);
  await settle();
  await showBoard();
  await chooseStatus("T-ZZ900", "In review");
  const order = () =>
    [
      ...document
        .querySelector('[aria-label="In review column"]')!
        .querySelectorAll("[data-board-reference]"),
    ].map((card) => card.getAttribute("data-board-reference"));
  // The local numbers are 40, 37, 36, 34; the reference counters do not compare.
  expect(order()).toEqual(["T-AA1", "T-KQ37", "T-ZZ900", "T-KQ34"]);
  resolve();
  await settle();
  expect(order()).toEqual(["T-AA1", "T-KQ37", "T-ZZ900", "T-KQ34"]);
});

test("dragging a card says nothing of refusal in its own column, and Add waits", async () => {
  saved[0] = { ...ticket(1), source: external() };
  render(<App />);
  await settle();
  await showBoard();
  boardGeometry();
  startDrag();
  movePointer(100); // over its own column
  const todo = screen.getByRole("region", { name: "Todo column" });
  expect(within(todo).queryByText("Can't move here")).toBeNull();
  expect(todo.getAttribute("data-drop-allowed")).toBeNull();
  movePointer(1000);
  expect(
    within(screen.getByRole("region", { name: "Done column" })).getByText(
      "Can't move here",
    ),
  ).toBeTruthy();
  expect(
    screen
      .getByRole("region", { name: "Ticket status board" })
      .hasAttribute("data-dragging"),
  ).toBe(true);
  releasePointer(1000);
  expect(
    screen
      .getByRole("region", { name: "Ticket status board" })
      .hasAttribute("data-dragging"),
  ).toBe(false);
});

test("a named board tag discloses its description on keyboard focus", async () => {
  saved = [{ ...ticket(1), tags: ["bug"] }];
  localStorage.setItem(
    "ticketd.preferences",
    JSON.stringify({ ticketLayout: "board" }),
  );
  const fallback = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(async (command: string, args) =>
    command === "ticket_tag_vocabulary"
      ? {
          groups: [{ id: "type", name: "Type" }],
          tags: [
            {
              id: "bug",
              name: "bug",
              group_id: "type",
              description: "A broken behavior",
            },
          ],
          read_only: false,
        }
      : fallback(command, args),
  );
  render(<App />);
  await settle();

  const tag = screen.getByRole("img", { name: "Type: bug" });
  expect(tag.closest("button")).toBeNull();
  expect(tag.tabIndex).toBe(0);
  fireEvent.keyDown(document.body, { key: "Tab" });
  act(() => tag.focus());
  await settle();
  expect(screen.getByRole("tooltip").textContent).toContain(
    "A broken behavior",
  );
});

test("a Type filter carries the same choices from the list into the board columns", async () => {
  saved = [
    { ...ticket(1), title: "Bug fixture", tags: ["bug"] },
    { ...ticket(2), title: "Design fixture", tags: ["design"] },
    { ...ticket(3, "In review"), title: "Unclassified fixture", tags: [] },
  ];
  const defaultInvoke = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(
    async (command: string, args?: { filter: FindFilter }) => {
      if (command === "ticket_tag_vocabulary")
        return {
          groups: [{ id: "type", name: "Type" }],
          tags: [
            { id: "bug-id", name: "bug", group_id: "type" },
            { id: "design-id", name: "design", group_id: "type" },
          ],
          read_only: false,
        };
      const filter = args?.filter;
      const type = filter?.tag_groups?.[0];
      if (!filter || !type) return defaultInvoke(command, args);
      expect(type).toMatchObject({ group_id: "type", tag_ids: ["bug-id"] });
      const matches = matching(filter).filter(
        (item) => item.id === "1" || (type.include_empty && item.id === "3"),
      );
      if (command === "count_tickets") return counts(matches);
      if (command === "find_tickets_with_updates")
        return matches.map((ticket) => ({ ticket, latest_update: null }));
      return defaultInvoke(command, args);
    },
  );
  render(<App />);
  await settle();
  expect(screen.getByRole("button", { name: /Design fixture/ })).toBeTruthy();

  await chooseFilter("Type", "bug");
  await settle();
  expect(screen.getByRole("button", { name: /Bug fixture/ })).toBeTruthy();
  expect(screen.queryByRole("button", { name: /Design fixture/ })).toBeNull();
  expect(
    screen.queryByRole("button", { name: /Unclassified fixture/ }),
  ).toBeNull();

  await chooseFilter("Type", "No type");
  await settle();
  expect(screen.getByLabelText("Active filters").textContent).toContain(
    "Typebug or no type",
  );
  expect(
    screen.getByRole("button", { name: /Unclassified fixture/ }),
  ).toBeTruthy();
  await showBoard();

  expect(
    screen.getByRole("button", { name: "Filters, 1 active" }),
  ).toBeTruthy();
  expect(screen.getByRole("button", { name: /Bug fixture/ })).toBeTruthy();
  expect(
    screen.getByRole("button", { name: /Unclassified fixture/ }),
  ).toBeTruthy();
  expect(screen.queryByRole("button", { name: /Design fixture/ })).toBeNull();
  expect(bridge.invoke).toHaveBeenCalledWith("count_tickets", {
    filter: expect.objectContaining({
      status: null,
      tag_groups: [
        { group_id: "type", tag_ids: ["bug-id"], include_empty: true },
      ],
    }),
  });
});

test("manual scrolling on the Board scroll container cancels an in-flight multi-page column jump", async () => {
  saved = Array.from({ length: 150 }, (_, index) => ticket(index + 1));
  const requestedOffsets: number[] = [];
  let resolvePage1!: (rows: { ticket: Ticket; latest_update: null }[]) => void;
  const page1Pending = new Promise<{ ticket: Ticket; latest_update: null }[]>(
    (resolve) => {
      resolvePage1 = resolve;
    },
  );

  const defaultInvoke = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(
    async (command: string, args?: { filter?: FindFilter; query?: string }) => {
      if (command === "search_tickets") {
        const query = args?.query ?? "";
        return saved.filter(
          (item) =>
            item.reference.includes(query) || item.title.includes(query),
        );
      }
      if (
        command === "find_tickets_with_updates" &&
        args?.filter?.status === "Todo"
      ) {
        requestedOffsets.push(args.filter.offset);
        if (args.filter.offset === 50) return page1Pending;
      }
      return defaultInvoke(command, args as never);
    },
  );

  localStorage.setItem(
    "ticketd.preferences",
    JSON.stringify({ ticketLayout: "board" }),
  );
  render(<App />);
  await settle();
  expect(requestedOffsets).toEqual([0]);

  await import("@/app/CommandPalette");
  fireEvent.click(screen.getByRole("button", { name: "Search or jump to…" }));
  await settle(50);
  fireEvent.change(
    screen.getByRole("combobox", { name: "Search tickets and destinations" }),
    { target: { value: "T-KQ120" } },
  );
  await settle(200);
  fireEvent.click(screen.getByRole("option", { name: /T-KQ120/ }));
  await settle();

  // The jump is actively paging Todo (page 1 in flight); T-KQ120 is not loaded yet.
  expect(requestedOffsets).toEqual([0, 50]);

  const todoBody = document.querySelector<HTMLElement>(
    '[data-board-status="Todo"] .board-column-body',
  )!;
  fireEvent.wheel(todoBody, { deltaY: 40 });
  fireEvent.scroll(todoBody);
  await settle();

  resolvePage1(
    saved.slice(50, 100).map((item) => ({ ticket: item, latest_update: null })),
  );
  await settle();

  expect(requestedOffsets).toEqual([0, 50]);
});

test("a failed count refresh keeps saved totals without promising a stale page size", async () => {
  saved = Array.from({ length: 51 }, (_, i) => ticket(i + 1));
  render(<App />);
  await settle();
  await showBoard();
  const todo = within(screen.getByRole("region", { name: "Todo column" }));
  expect(todo.getByRole("button", { name: "Show 1 more Todo" })).toBeTruthy();
  countOverride = () => Promise.reject(new Error("total unavailable"));
  saved = Array.from({ length: 100 }, (_, i) => ticket(i + 1));
  change++;
  await settle(2000);
  expect(todo.getByLabelText("51 matching tickets")).toBeTruthy();
  fireEvent.click(todo.getByRole("button", { name: "Show more Todo" }));
  await settle();
  expect(todo.getAllByRole("button", { name: /^T-KQ\d+/ })).toHaveLength(100);
});

test("board cards show a raster cover image caption and count only when cover_image is present", async () => {
  const { compactFixture } = await import("@/test/ticket-row-fixtures");
  bridge.directRows = true;
  saved = [ticket(1), ticket(2, "In review")];
  const defaultInvoke = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(
    async (
      command: string,
      args?: { filter?: FindFilter; withContinuation?: boolean; id?: string },
    ) => {
      if (command === "attachment_preview" && args?.id === "att-cover") {
        return {
          attachment: {
            id: "att-cover",
            display_name: "Board preview",
            original_filename: "board-preview.png",
            size_bytes: 1,
            kind: "local_snapshot",
            uploaded_copy: false,
            locator: "local/board-preview.png",
            quarantined: false,
            purge_state: "retained",
            added_at: null,
          },
          status: "missing",
          media_type: null,
          can_open: false,
          message: null,
          usage: { total: 0, entries: [], legacy_drafts_pending: false },
        };
      }
      if (command === "find_ticket_rows" && args?.filter) {
        const rows = matching(args.filter).map((item) => ({
          ...compactFixture(item),
          ...(item.reference === "T-KQ2"
            ? {
                cover_image: {
                  id: "att-cover",
                  display_name: "Board preview",
                  original_filename: "board-preview.png",
                  locator: "local/board-preview.png",
                  image_count: 2,
                },
              }
            : {}),
        }));
        return args.withContinuation ? { rows, next_offset: null } : rows;
      }
      return defaultInvoke(command, args as never);
    },
  );
  render(<App />);
  await settle();
  await showBoard();
  const withImage = document.querySelector(
    '[data-ticket-reference="T-KQ2"]',
  ) as HTMLElement;
  const withoutImage = document.querySelector(
    '[data-ticket-reference="T-KQ1"]',
  ) as HTMLElement;
  expect(withImage.querySelector(".board-card-media-name")?.textContent).toBe(
    "Board preview",
  );
  expect(withImage.querySelector(".board-card-media-count")?.textContent).toBe(
    "2 images",
  );
  expect(withoutImage.querySelector(".board-card-media")).toBeNull();
  // A card with pictures says which key looks at them.
  expect(
    withImage
      .querySelector("[data-board-reference]")!
      .getAttribute("aria-keyshortcuts"),
  ).toContain("Space");
});

test("a card that waits for a person comes first in its column", async () => {
  saved = [ticket(1), ticket(2), ticket(3)];
  const defaultInvoke = bridge.invoke.getMockImplementation()!;
  const [agent] = ticketAgentFixtures().two;
  bridge.invoke.mockImplementation((command: string, args?: never) =>
    command === "chat_overview"
      ? Promise.resolve({
          needs_you: 1,
          unread: 0,
          app_icon: 0,
          working: 1,
          ticket_agents: [
            ["3", [{ ...agent, question: { id: "q", summary: "Skip?" } }]],
          ],
        })
      : command === "chat_harness_catalog"
        ? Promise.resolve([])
        : defaultInvoke(command, args),
  );
  const client = createHostChatClient({
    ...tauriBridge(),
    listen: async () => () => {},
  });
  render(
    <ChatClientContext value={client}>
      <App />
    </ChatClientContext>,
  );
  await settle();
  await showBoard();

  expect(
    Array.from(
      screen
        .getByRole("region", { name: "Todo column" })
        .querySelectorAll("[data-board-reference]"),
      (card) => card.getAttribute("data-board-reference"),
    ),
  ).toEqual(["T-KQ3", "T-KQ1", "T-KQ2"]);
});

test("leaving a card clears its blocker trace after the blocker is gone", async () => {
  saved = [
    {
      ...ticket(1),
      availability: "Blocked",
      prerequisites: [{ ...ticket(2, "In progress"), unresolved: true }],
    },
    ticket(2, "In progress"),
  ];
  render(<App />);
  await settle();
  await showBoard();
  const board = screen.getByRole("region", { name: "Ticket status board" });
  const card = () => screen.getByRole("button", { name: /T-KQ1.*Ticket 1/ });
  fireEvent.pointerEnter(card(), { pointerType: "mouse" });
  expect(board.getAttribute("data-relations")).toBe("ticket");

  saved = [ticket(1), saved[1]!];
  await chooseStatus("T-KQ2", "Done");
  await settle();
  fireEvent.pointerLeave(card(), { pointerType: "mouse" });

  expect(board.getAttribute("data-relations")).toBeNull();
});

test("a card shows its Agent's face, and A on the card opens the Agent picker", async () => {
  saved = [
    {
      ...ticket(1),
      assigned_agent: {
        id: "folio",
        name: "Folio",
        handle: "folio",
        avatar: "",
        available: false,
      },
    },
  ];
  render(<App />);
  await settle();
  await showBoard();
  // Closes the layout popover, which would hold the keys.
  fireEvent.keyDown(document.activeElement!, { key: "Escape" });
  await settle();
  const card = screen.getByRole("button", { name: /T-KQ1.*Ticket 1/ });
  const face = card
    .closest(".board-card-container")!
    .querySelector(":scope > .board-card-agent")!;
  expect(face.textContent).toBe("Folio");
  expect(face.querySelector(".agent-gone")).toBeTruthy();
  card.focus();
  fireEvent.keyDown(card, { key: "a" });
  await settle(100);
  expect(screen.getByRole("dialog", { name: "Agent" })).toBeTruthy();
  expect(
    screen.getByText("Folio was removed. Pick another Agent."),
  ).toBeTruthy();
  fireEvent.keyDown(document.activeElement!, { key: "Escape" });
  await settle(100);
  expect(screen.queryByRole("dialog", { name: "Agent" })).toBeNull();
  expect(document.activeElement).toBe(card);
});

test.each(["card", "list row"])(
  "Esc and Assign give the focus back to the %s",
  async (place) => {
    const defaultInvoke = bridge.invoke.getMockImplementation()!;
    bridge.invoke.mockImplementation(async (command: string, args: never) => {
      if (command === "agent_list")
        return [
          {
            id: "folio",
            name: "Folio",
            handle: "folio",
            handle_ambiguous: false,
            avatar: "",
            description: "Drafts.",
            instructions: "",
            preferences: "",
            runs_with: { harness: "claude-code", model: null },
            advisers: [],
          },
        ];
      if (command === "project_agents") return [];
      if (command === "change_ticket") return saved[0];
      return defaultInvoke(command, args);
    });
    render(<App />);
    await settle();
    if (place === "card") {
      await showBoard();
      // Closes the layout popover, which would hold the keys.
      fireEvent.keyDown(document.activeElement!, { key: "Escape" });
      await settle();
    }
    const row = screen
      .getAllByRole("button", { name: /T-KQ1.*Ticket 1/ })
      .at(-1)!;
    async function pick() {
      row.focus();
      fireEvent.keyDown(row, { key: "a" });
      await settle(100);
      return screen.getByRole("dialog", { name: "Agent" });
    }
    await pick();
    fireEvent.keyDown(document.activeElement!, { key: "Escape" });
    await settle(100);
    expect(document.activeElement).toBe(row);

    fireEvent.click(
      within(await pick()).getByRole("option", { name: /Folio/ }),
    );
    fireEvent.click(screen.getByRole("button", { name: "Assign" }));
    await settle(100);
    expect(screen.queryByRole("dialog", { name: "Agent" })).toBeNull();
    expect(document.activeElement).toBe(row);
    bridge.invoke.mockImplementation(defaultInvoke);
  },
);
