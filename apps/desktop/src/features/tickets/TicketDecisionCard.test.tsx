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
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { bridgeDefault, unknownCommands } from "@/test/bridge-defaults";
import { TestOpenTicket } from "./open-ticket/testing";
import { StatusLineRegion } from "@/components/ui/status-line";
import { ticketAgentFixtures } from "@/features/chats/ticket-agent-fixtures";
import { ChatClientContext } from "@/features/chats/client";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";
import { isMacPlatform } from "@/lib/platform";
import type { Evidence, Ticket } from "@/lib/api/client";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TicketPage } from "./TicketPage";
import { InspectingChatId } from "./navigation";
import { AgentContext } from "./ticket-agent-context";
import type { TicketAgentState } from "./ticket-agent-state";
import { applyTokens, instantTokens, rootTokens } from "@/test/motion-tokens";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);

const SEND_BACK_LABEL = "Ask for a change · In progress";

const review: Ticket = {
  id: "review",
  reference: "T-KQ1",
  title: "Ship the rail",
  body: "## Draft\n\n- [x] An unrelated task\n\n## How would you know it worked?\n\n- [x] One\n- [ ] Two\n\n## Links\n\n- [x] Another unrelated task",
  status: "In review",
  status_history_number: 7,
  trashed: false,
  tags: [],
  project_id: null,
  plan_id: null,
  availability: null,
  parent: null,
  children: [],
  prerequisites: [],
};

let ticket: Ticket;
let latest: ReturnType<typeof update> | null;
let evidence: { items: Evidence[]; total: number; proof: Evidence[] };
let writeFailure: string | null;
let reportFailure: string | null;
let candidates: Ticket[];
function update(text: string): {
  activity_id: string;
  brief: { text: string; truncated: boolean };
  reported_at: string;
  updated_at: string;
  editing_agent: string | null;
  supporting_document_id: null;
} {
  return {
    activity_id: "report",
    brief: { text, truncated: false },
    reported_at: "2026-11-28T03:00:00Z",
    updated_at: "2026-11-28T03:00:00Z",
    editing_agent: "codex",
    supporting_document_id: null,
  };
}
beforeEach(() => {
  localStorage.clear();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  ticket = review;
  latest = update("Implemented the rail.");
  evidence = { items: [], total: 0, proof: [] };
  writeFailure = null;
  reportFailure = null;
  candidates = [];
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    if (command === "show_ticket")
      return (
        candidates.find(
          ({ reference }) =>
            reference === (args as { reference: string }).reference,
        ) ?? ticket
      );
    if (command === "latest_update") {
      if (reportFailure)
        throw { code: reportFailure, message: "Cannot read report." };
      return latest;
    }
    if (command === "ticket_evidence_page") return evidence;
    if (command === "contextual_relationships" && ticket.prerequisites.length) {
      const base = bridgeDefault(command) as {
        relationships: Record<string, unknown>;
      };
      return {
        relationships: {
          ...base.relationships,
          prerequisites: {
            items: ticket.prerequisites.map((blocker) => ({
              ...blocker,
              title: { text: blocker.title },
            })),
            next_offset: null,
          },
        },
      };
    }
    if (command === "change_ticket") {
      if (writeFailure) throw { code: writeFailure, message: "Cannot write." };
      const patch = (
        args as {
          patch: {
            status: string;
            expected_status: string;
            expected_status_history_number?: number;
          };
        }
      ).patch;
      if (
        ticket.status !== patch.expected_status ||
        (patch.expected_status_history_number !== undefined &&
          patch.expected_status_history_number !==
            (ticket.status_history_number ?? 0))
      )
        throw { code: "conflict", message: "This ticket has changed." };
      ticket = {
        ...ticket,
        status: patch.status,
        status_history_number: (ticket.status_history_number ?? 0) + 1,
      };
      return ticket;
    }
    if (command === "send_back") {
      if (writeFailure) throw { code: writeFailure, message: "Cannot write." };
      const { brief, expectedStatusHistoryNumber } = args as {
        brief: string;
        expectedStatusHistoryNumber?: number;
      };
      if (
        ticket.status !== "In review" ||
        (expectedStatusHistoryNumber !== undefined &&
          expectedStatusHistoryNumber !== (ticket.status_history_number ?? 0))
      )
        throw { code: "conflict", message: "This ticket has changed." };
      latest = {
        ...update(brief),
        activity_id: "send-back",
        editing_agent: null,
      };
      ticket = {
        ...ticket,
        status: "In progress",
        status_history_number: (ticket.status_history_number ?? 0) + 1,
      };
      return {
        ...ticket,
        review_delivery: {
          status: { kind: "unavailable", reason: "no_credit" },
          problem: null,
          can_retry: false,
        },
      };
    }
    if (command === "undo_send_back") {
      latest = update("Implemented the rail.");
      ticket = { ...ticket, status: "In review" };
      return ticket;
    }
    if (command === "add_activity_with_details") {
      if (writeFailure) throw { code: writeFailure, message: "Cannot write." };
      const { brief } = args as { brief: string };
      latest = update(brief);
      return {
        id: latest.activity_id,
        ticket_id: ticket.id,
        brief,
        reported_at: latest.reported_at,
        updated_at: latest.updated_at,
        editing_agent: null,
        supporting_document_id: null,
      };
    }
    if (command === "is_following") return false;
    if (command === "reminder") return null;
    return bridgeDefault(command, args as { reference?: string });
  });
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  bridge.invoke.mockReset();
  expect(unknownCommands.splice(0)).toEqual([]);
});

function open(select = vi.fn(), reviewQueue = [ticket]) {
  candidates = reviewQueue.filter(
    ({ reference }) => reference !== ticket.reference,
  );
  return render(ticketView(select, reviewQueue));
}

function ticketView(
  select: (reference: string | null) => void,
  reviewQueue: Ticket[],
  readReviewQueue = async () => reviewQueue,
  agentState: TicketAgentState | null = null,
  signal?: ReturnType<typeof fakeChangeSignal>,
  besidePlan = false,
) {
  return (
    <StatusLineRegion>
      <TestOpenTicket ticket={ticket} {...(signal && { signal })}>
        <AgentContext.Provider
          value={
            agentState && {
              reference: ticket.reference,
              openedWithCard: true,
              ready: true,
              state: agentState,
              reportUnknownAnswer: () => {},
              update: null,
            }
          }
        >
          <TicketPage
            active
            {...(besidePlan && { tabPlan: vi.fn() })}
            readReviewQueue={readReviewQueue}
            projects={[]}
            plans={[]}
            select={select}
            noteTarget={null}
            mention={null}
            onMention={vi.fn()}
          />
        </AgentContext.Provider>
      </TestOpenTicket>
    </StatusLineRegion>
  );
}

test("a saved Agent's update shows its face, not its app's mark", async () => {
  latest = {
    ...update("Implemented the rail."),
    editing_agent: "Iris",
    origin: {
      id: "origin-1",
      created_at: "2026-11-28T03:00:00Z",
      actor: "Iris",
      agent_id: "iris",
      device_label: "Studio",
      checkout_label: null,
      channel: "command_line",
      source_label: null,
    },
  } as ReturnType<typeof update>;
  const invoke = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(async (command: string, args?: object) =>
    command === "agent_list"
      ? [
          {
            id: "iris",
            name: "Iris",
            handle: "iris",
            handle_ambiguous: false,
            avatar: "cat",
            description: "",
            instructions: "",
            preferences: "",
            runs_with: { harness: "claude-code", model: null },
            advisers: [],
          },
        ]
      : invoke(command, args),
  );
  open();
  const card = await screen.findByRole("region", { name: "Ready for review" });
  await waitFor(() =>
    expect(card.querySelector('.agent-face[data-face="cat"]')).not.toBeNull(),
  );
});

test("a report read failure offers Retry without claiming there is no report", async () => {
  reportFailure = "failed";
  open();
  const card = within(
    await screen.findByRole("region", { name: "Ready for review" }),
  );
  expect(await card.findByText("Couldn't load the latest update")).toBeTruthy();
  expect(card.queryByText("No report yet")).toBeNull();
  reportFailure = null;
  fireEvent.click(card.getByRole("button", { name: "Retry" }));
  expect(await card.findByText("Implemented the rail.")).toBeTruthy();
});

test("a truncated report stays readable while Retry loads its full text", async () => {
  const report = update("Implemented the rail.");
  latest = {
    ...report,
    brief: { text: "Implemented the rail.", truncated: true },
  };
  const invoke = bridge.invoke.getMockImplementation()!;
  const readFullReport = vi
    .fn()
    .mockRejectedValueOnce({
      code: "failed",
      message: "Cannot read the full report.",
    })
    .mockResolvedValue({
      id: report.activity_id,
      ticket_id: ticket.id,
      brief: "Implemented the rail. Verified keyboard navigation.",
      reported_at: report.reported_at,
      updated_at: report.updated_at,
      editing_agent: report.editing_agent,
      supporting_document_id: null,
    });
  bridge.invoke.mockImplementation((command: string, args?: object) =>
    command === "get_activity" ? readFullReport(args) : invoke(command, args),
  );

  open();
  const card = within(
    await screen.findByRole("region", { name: "Ready for review" }),
  );
  const error = await card.findByRole("alert");
  expect(error.textContent).toContain("Couldn't load the full report");
  expect(card.getByText("Implemented the rail.")).toBeTruthy();
  fireEvent.click(within(error).getByRole("button", { name: "Retry" }));
  expect(await card.findByText("Verified keyboard navigation.")).toBeTruthy();
  expect(card.getByText("Implemented the rail.")).toBeTruthy();
  expect(card.queryByRole("alert")).toBeNull();
  expect(readFullReport.mock.calls).toEqual([
    [{ reference: ticket.reference, id: report.activity_id }],
    [{ reference: ticket.reference, id: report.activity_id }],
  ]);
});

test("a reviewer reads the latest report and jumps to the acceptance checklist", async () => {
  open();
  const card = within(
    await screen.findByRole("region", { name: "Ready for review" }),
  );
  expect(await card.findByText("Implemented the rail.")).toBeTruthy();
  expect(card.getByText("codex")).toBeTruthy();
  fireEvent.click(card.getByRole("button", { name: "Acceptance 1 of 2" }));
  await waitFor(() =>
    expect(document.activeElement).toBe(
      screen.getByRole("heading", { name: "How would you know it worked?" }),
    ),
  );
});

test("a review decision uses the current status, stays on the ticket and offers Undo", async () => {
  const select = vi.fn();
  open(select);
  fireEvent.click(await screen.findByRole("button", { name: "Move to Done" }));
  const card = await screen.findByRole("region", { name: "Done" });
  expect(within(card).getByText("Done · just now · by you")).toBeTruthy();
  expect(document.activeElement).toBe(
    within(card).getByText("Nothing else in review"),
  );
  expect(screen.getByText("Moved T-KQ1 to Done")).toBeTruthy();
  expect(select).not.toHaveBeenCalled();
  expect(bridge.invoke).toHaveBeenCalledWith("change_ticket", {
    reference: "T-KQ1",
    patch: {
      expected_status: "In review",
      expected_status_history_number: 7,
      status: "Done",
    },
    requestId: expect.any(String),
  });
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  expect(
    await screen.findByRole("region", { name: "Ready for review" }),
  ).toBeTruthy();
  expect(bridge.invoke).toHaveBeenCalledWith("change_ticket", {
    reference: "T-KQ1",
    patch: {
      expected_status: "Done",
      expected_status_history_number: 8,
      status: "In review",
    },
    requestId: expect.any(String),
  });
});

test("a delayed Undo reply leaves the newer review decision visible", async () => {
  const signal = fakeChangeSignal();
  const invoke = bridge.invoke.getMockImplementation()!;
  let finishUndo!: () => void;
  const undoPending = new Promise<void>((resolve) => {
    finishUndo = resolve;
  });
  let holdRefresh = false;
  let finishRefresh!: () => void;
  const refreshPending = new Promise<void>((resolve) => {
    finishRefresh = resolve;
  });
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    const result = await invoke(command, args);
    if (
      command === "change_ticket" &&
      (args as { patch: { status: string } }).patch.status === "In review"
    ) {
      await undoPending;
    } else if (command === "show_ticket" && holdRefresh) {
      await refreshPending;
    }
    return result;
  });

  render(ticketView(vi.fn(), [ticket], undefined, null, signal));
  fireEvent.click(await screen.findByRole("button", { name: "Move to Done" }));
  await screen.findByRole("region", { name: "Done" });
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  await waitFor(() => expect(ticket.status).toBe("In review"));
  await act(async () => signal.change());

  const reviewCard = within(
    await screen.findByRole("region", { name: "Ready for review" }),
  );
  fireEvent.click(
    reviewCard.getByRole("button", { name: /^Ask for a change/ }),
  );
  fireEvent.change(
    reviewCard.getByRole("textbox", { name: "What needs to change?" }),
    { target: { value: "Feedback for the new review." } },
  );
  fireEvent.click(
    await reviewCard.findByRole("button", { name: SEND_BACK_LABEL }),
  );
  await screen.findByRole("region", { name: "Change requested" });
  holdRefresh = true;
  try {
    await act(async () => finishUndo());
    const newerDecision = within(
      screen.getByRole("region", { name: "Change requested" }),
    );
    expect(
      newerDecision.getByText("Feedback for the new review."),
    ).toBeTruthy();
    expect(
      screen.getByText("Asked for a change on T-KQ1 · In progress"),
    ).toBeTruthy();
    expect(screen.getByRole("button", { name: "Undo" })).toBeTruthy();
  } finally {
    await act(async () => finishRefresh());
  }
});

test("Reply posts an update in the card and keeps the ticket In progress", async () => {
  ticket = { ...review, status: "In progress" };
  open();
  const card = within(
    await screen.findByRole("region", { name: "Latest update" }),
  );
  expect(card.queryByText("Acceptance 1 of 2")).toBeNull();
  fireEvent.click(card.getByRole("button", { name: "Reply" }));
  const field = card.getByRole("textbox", { name: "Reply" });
  expect(document.activeElement).toBe(field);
  fireEvent.change(field, {
    target: { value: "Please include the screenshots." },
  });
  fireEvent.click(card.getByRole("button", { name: "Post update" }));
  expect(await card.findByText("Please include the screenshots.")).toBeTruthy();
  expect(
    screen.getByRole("button", { name: "Status: In progress" }),
  ).toBeTruthy();
  expect(bridge.invoke).toHaveBeenCalledWith("add_activity_with_details", {
    reference: "T-KQ1",
    brief: "Please include the screenshots.",
    details: null,
    existingDocumentId: null,
    requestId: expect.any(String),
  });
});

test("a successful Reply retry leaves a newer draft open", async () => {
  ticket = { ...review, status: "In progress" };
  writeFailure = "failed";
  open();
  const card = within(
    await screen.findByRole("region", { name: "Latest update" }),
  );
  fireEvent.click(card.getByRole("button", { name: "Reply" }));
  const field = card.getByRole("textbox", { name: "Reply" });
  fireEvent.change(field, { target: { value: "First reply" } });
  fireEvent.click(card.getByRole("button", { name: "Post update" }));
  const retry = await screen.findByRole("button", { name: "Retry" });
  fireEvent.change(field, { target: { value: "New draft" } });

  writeFailure = null;
  fireEvent.click(retry);
  expect(await card.findByText("First reply")).toBeTruthy();
  expect(card.getByRole("textbox", { name: "Reply" })).toHaveProperty(
    "value",
    "New draft",
  );
  const writes = bridge.invoke.mock.calls.filter(
    ([command]) => command === "add_activity_with_details",
  );
  expect(writes).toHaveLength(2);
  expect(writes[1]).toEqual(writes[0]);
});

test.each([false, true])(
  "Reply retries failed draft storage only for an unchanged submission (edited=%s)",
  async (edited) => {
    ticket = { ...review, status: "In progress" };
    open();
    const card = within(
      await screen.findByRole("region", { name: "Latest update" }),
    );
    fireEvent.click(card.getByRole("button", { name: "Reply" }));
    const field = card.getByRole("textbox", { name: "Reply" });
    fireEvent.change(field, { target: { value: "First reply" } });

    const storage = vi
      .spyOn(Storage.prototype, "setItem")
      .mockImplementationOnce(() => {
        throw new Error("Local storage is unavailable");
      });
    try {
      fireEvent.click(card.getByRole("button", { name: "Post update" }));
      const retry = await screen.findByRole("button", { name: "Retry" });
      const writes = () =>
        bridge.invoke.mock.calls.filter(
          ([command]) => command === "add_activity_with_details",
        );
      expect(writes()).toHaveLength(0);
      const submitted = storage.mock.calls.find(
        ([key]) => key === "ticketd:reply:review",
      );
      const requestId = JSON.parse(submitted![1]).requestId;

      if (edited)
        fireEvent.change(field, { target: { value: "A newer draft" } });
      fireEvent.click(retry);
      if (edited) {
        await waitFor(() => expect(retry).toHaveProperty("disabled", false));
        expect(writes()).toHaveLength(0);
        expect(field).toHaveProperty("value", "A newer draft");
      } else {
        expect(await card.findByText("First reply")).toBeTruthy();
        expect(writes()).toEqual([
          [
            "add_activity_with_details",
            expect.objectContaining({ brief: "First reply", requestId }),
          ],
        ]);
      }
    } finally {
      storage.mockRestore();
    }
  },
);

test("a duplicate leaves its latest update to Activity", async () => {
  ticket = { ...review, status: "Duplicate" };
  open();
  await waitFor(() =>
    expect(bridge.invoke).toHaveBeenCalledWith(
      "latest_update",
      expect.anything(),
    ),
  );
  expect(screen.queryByRole("region", { name: "Latest update" })).toBeNull();
});

test.each(["Todo", "Done", "Canceled", "Trash"])(
  "the latest report in %s does not expose review decisions",
  async (status) => {
    ticket = {
      ...review,
      status: status === "Trash" ? "In review" : status,
      trashed: status === "Trash",
    };
    open();
    await screen.findByText("How would you know it worked?");
    if (status === "Trash") {
      expect(
        screen.queryByRole("region", { name: "Latest update" }),
      ).toBeNull();
    } else {
      expect(
        await screen.findByRole("region", { name: "Latest update" }),
      ).toBeTruthy();
    }
    expect(
      screen.queryByRole("region", {
        name: /Ready for review|Done/,
      }),
    ).toBeNull();
  },
);

test("an unreported review is still actionable and has no empty acceptance count", async () => {
  latest = null;
  ticket = {
    ...review,
    body: `## Acceptance criteria

A paragraph without a checklist.`,
  };
  open();
  const card = within(
    await screen.findByRole("region", { name: "Ready for review" }),
  );
  const notice = await card.findByText("No report yet");
  const state = card.getByRole("heading", { name: "Ready for review" });
  expect(state.parentElement?.contains(notice)).toBe(true);
  expect(card.queryByRole("button", { name: /Acceptance/ })).toBeNull();
  expect(card.getByRole("button", { name: "Move to Done" })).toBeTruthy();
});

test("Show full report expands a 120px clamped multi-paragraph report", async () => {
  latest = update(`First paragraph.

Second paragraph.

Third paragraph.

Fourth paragraph.

Fifth paragraph.`);
  // JSDOM does no layout. Supply a rendered height past the 120px clamp.
  const height = vi
    .spyOn(HTMLElement.prototype, "scrollHeight", "get")
    .mockReturnValue(180);
  try {
    open();
    const card = within(
      await screen.findByRole("region", { name: "Ready for review" }),
    );
    const more = await card.findByRole("button", { name: "Show full report" });
    expect(more.getAttribute("aria-expanded")).toBe("false");
    const prose = document.querySelector(".ticket-decision-prose");
    expect(prose?.hasAttribute("data-clamped")).toBe(true);
    expect(prose?.hasAttribute("data-overflows")).toBe(true);
    fireEvent.click(more);
    expect(
      card
        .getByRole("button", { name: "Show less" })
        .getAttribute("aria-expanded"),
    ).toBe("true");
    expect(prose?.hasAttribute("data-clamped")).toBe(false);
    expect(card.getByText("Fifth paragraph.")).toBeTruthy();
  } finally {
    height.mockRestore();
  }
});

test("tabbing to a clipped report link expands the report and reveals the focused link", async () => {
  latest = update(
    "[First link](https://example.test/first)\n\nAdditional report text.\n\n[Deep link](https://example.test/deep)",
  );
  const height = vi
    .spyOn(HTMLElement.prototype, "scrollHeight", "get")
    .mockReturnValue(240);
  try {
    const user = userEvent.setup();
    const { container } = render(
      <div className="detail-scroll">{ticketView(vi.fn(), [ticket])}</div>,
    );
    const card = within(
      await screen.findByRole("region", { name: "Ready for review" }),
    );
    const toggle = await card.findByRole("button", {
      name: "Show full report",
    });
    const prose = document.getElementById(
      toggle.getAttribute("aria-controls")!,
    )!;
    const scroller = container.querySelector<HTMLElement>(".detail-scroll")!;
    const first = within(prose).getByRole("link", { name: "First link" });
    const deep = within(prose).getByRole("link", { name: "Deep link" });
    vi.spyOn(scroller, "clientHeight", "get").mockReturnValue(160);
    vi.spyOn(scroller, "getBoundingClientRect").mockReturnValue(
      new DOMRect(0, 50, 320, 160),
    );
    vi.spyOn(prose, "getBoundingClientRect").mockReturnValue(
      new DOMRect(0, 80, 320, 120),
    );
    vi.spyOn(first, "getBoundingClientRect").mockReturnValue(
      new DOMRect(0, 80, 80, 20),
    );
    vi.spyOn(deep, "getBoundingClientRect").mockImplementation(
      () =>
        new DOMRect(
          0,
          250 - (prose.hasAttribute("data-clamped") ? prose.scrollTop : 0),
          80,
          20,
        ),
    );

    act(() => first.focus());
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    expect(scroller.scrollTop).toBe(0);

    // Chromium can scroll overflow:hidden before the focus event reaches React.
    prose.scrollTop = 100;
    await user.tab();
    expect(document.activeElement).toBe(deep);
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    expect(scroller.scrollTop).toBe(130);

    await user.tab();
    expect(document.activeElement).toBe(toggle);
    await user.keyboard("{Enter}");
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    expect(prose.scrollTop).toBe(0);
  } finally {
    height.mockRestore();
  }
});

test("empty In progress tickets suppress the decision card when zero updates and no live agent or error exist", async () => {
  latest = null;
  ticket = { ...review, status: "In progress" };
  open();
  await screen.findByRole("heading", { name: review.title, level: 1 });
  await waitFor(() =>
    expect(
      bridge.invoke.mock.calls.some(([command]) => command === "latest_update"),
    ).toBe(true),
  );
  expect(
    screen.queryByRole("region", {
      name: /Ready for review|Latest update|Done|Working|Agents on this ticket/,
    }),
  ).toBeNull();
  expect(screen.queryByText("No update yet")).toBeNull();
});

test("In progress ticket still renders the decision card when loading the update fails", async () => {
  latest = null;
  reportFailure = "failed";
  ticket = { ...review, status: "In progress" };
  open();
  const card = within(
    await screen.findByRole("region", { name: "Latest update" }),
  );
  expect(await card.findByText("Couldn't load the latest update")).toBeTruthy();
  expect(card.getByRole("button", { name: "Retry" })).toBeTruthy();
});

test("Open checks are deduplicated from report prose, capped at 2 inline, and expand on disclosure", async () => {
  latest = update(`Implemented the capture guard.

## Open checks

- [ ] Rotate \`EU-West\` signing secret
- [ ] Backfill \`settlement_locks\` index
- [ ] Rotate \`EU-West\` signing secret
- [ ] Verify canary latency in eu-west-1
- [ ] Confirm alert threshold with SRE`);
  open();

  const card = within(
    await screen.findByRole("region", { name: "Ready for review" }),
  );
  const list = within(await card.findByRole("list", { name: "Open checks" }));
  expect(list.getAllByRole("listitem")).toHaveLength(2);
  expect(list.getByText("Rotate EU-West signing secret")).toBeTruthy();
  expect(list.getByText("Backfill settlement_locks index")).toBeTruthy();
  expect(card.queryByText("Verify canary latency in eu-west-1")).toBeNull();
  // Deduplicated: not repeated inside the report prose.
  expect(card.queryByRole("heading", { name: "Open checks" })).toBeNull();
  expect(card.getAllByText("Rotate EU-West signing secret")).toHaveLength(1);

  const toggle = card.getByRole("button", { name: "+2 more open checks" });
  expect(toggle.getAttribute("aria-expanded")).toBe("false");
  fireEvent.click(toggle);
  expect(list.getAllByRole("listitem")).toHaveLength(4);
  expect(list.getByText("Verify canary latency in eu-west-1")).toBeTruthy();
  expect(list.getByText("Confirm alert threshold with SRE")).toBeTruthy();
  expect(
    card
      .getByRole("button", { name: "Show fewer checks" })
      .getAttribute("aria-expanded"),
  ).toBe("true");
});

test("a reviewer can inspect the linked artifact, exact revision and reported checks", async () => {
  const user = userEvent.setup();
  latest = update(`Implemented the rail.

## Open checks

- [ ] Windows smoke check

## Follow-up

Notify the team.`);
  const commitHash = "719c0a3dde3f569193da2429e1a9d6148e1b2079";
  const pullRequest = "https://github.com/example/project/pull/23";
  const pr = evidenceRecord("pull_request", "PR #23", pullRequest);
  const checked = evidenceRecord(
    "verification",
    "Regression suite",
    "23 tests passed.",
  );
  const commit = evidenceRecord("commit", "Reviewed revision", commitHash);
  const branch = evidenceRecord(
    "branch",
    "Implementation branch",
    "feature/review",
  );
  evidence = {
    items: [branch, commit, checked, pr],
    total: 4,
    proof: [pr, checked],
  };
  open();

  const card = within(
    await screen.findByRole("region", { name: "Ready for review" }),
  );
  const openChecks = await card.findByRole("list", { name: "Open checks" });
  expect(within(openChecks).getByText("Windows smoke check")).toBeTruthy();
  expect(card.getAllByText("Windows smoke check")).toHaveLength(1);
  expect(card.queryByRole("heading", { name: "Open checks" })).toBeNull();
  expect(card.getByText("Notify the team.")).toBeTruthy();
  expect(card.getByRole("button", { name: "Move to Done" })).toBeTruthy();
  expect(card.getByRole("button", { name: /^Ask for a change/ })).toBeTruthy();
  expect(card.getByRole("button", { name: "Acceptance 1 of 2" })).toBeTruthy();

  const trigger = await card.findByRole("button", { name: "Evidence 4" });
  trigger.focus();
  await user.keyboard("{Enter}");
  const picker = within(
    await screen.findByRole("dialog", { name: "Review evidence" }),
  );
  expect(picker.getByRole("link", { name: "PR #23" })).toHaveProperty(
    "href",
    pullRequest,
  );
  expect(picker.getByText("23 tests passed.")).toBeTruthy();
  expect(picker.getByText(commitHash)).toBeTruthy();
  await user.click(
    picker.getByRole("button", { name: "Copy Reviewed revision" }),
  );
  expect(await navigator.clipboard.readText()).toBe(commitHash);
  await user.keyboard("{Escape}");
  expect(document.activeElement).toBe(trigger);

  await user.keyboard("{Enter}");
  const all = await screen.findByRole("button", { name: "All evidence" });
  all.focus();
  await user.keyboard("{Enter}");
  await waitFor(() =>
    expect(document.activeElement).toBe(
      screen.getByRole("heading", { name: "Evidence 4" }),
    ),
  );
});

test("an explicit open check remains visible without evidence", async () => {
  latest = update(`Implemented the rail.

## Open checks

- [x] Chromium smoke check
- [ ] Run on [Windows](https://example.com/windows-test)

## Follow-up

- [ ] Notify the team`);
  open();

  const card = within(
    await screen.findByRole("region", { name: "Ready for review" }),
  );
  const list = within(await card.findByRole("list", { name: "Open checks" }));
  expect(list.getAllByRole("listitem")).toHaveLength(1);
  expect(list.getByText("Run on Windows")).toBeTruthy();
  expect(card.getByText("Chromium smoke check")).toBeTruthy();
  expect(card.getByRole("link", { name: "Windows" })).toHaveProperty(
    "href",
    "https://example.com/windows-test",
  );
  expect(card.queryByRole("button", { name: /^Evidence/ })).toBeNull();
  expect(card.getByText("Implemented the rail.")).toBeTruthy();
  expect(card.getByRole("button", { name: /^Ask for a change/ })).toBeTruthy();
});

test("ordinary report prose and checklist items do not become open checks", async () => {
  latest = update("Windows verification is pending.\n\n- [ ] Run again");
  open();

  const card = within(
    await screen.findByRole("region", { name: "Ready for review" }),
  );
  expect(
    await card.findByText("Windows verification is pending."),
  ).toBeTruthy();
  expect(card.queryByRole("list", { name: "Open checks" })).toBeNull();
});

test.each([
  ["working", true],
  ["interrupted", false],
] as const)(
  "the review stays actionable when a separate worker is %s",
  async (state, unidentified) => {
    latest = update("Started the Windows smoke check.");
    const result = {
      ...update("The sign-in result passed in Chromium."),
      activity_id: "completed-outcome",
    };
    const invoke = bridge.invoke.getMockImplementation()!;
    bridge.invoke.mockImplementation((command, args) =>
      command === "latest_review_report" ? result : invoke(command, args),
    );
    render(
      ticketView(vi.fn(), [ticket], undefined, {
        kind: state,
        agents: [
          {
            id: "trace-worker",
            chat_id: "trace-chat",
            chat_title: "Trace comparison",
            retention: "active",
            harness_name: "Codex",
            title: "Compare traces",
            started_at: result.reported_at,
            work: {
              id: "check-traces",
              task: "Compare traces",
              state,
              unidentified_sub_agent: unidentified,
            },
          },
        ],
      }),
    );
    const card = within(
      await screen.findByRole("region", { name: "Ready for review" }),
    );
    expect(
      await card.findByText("The sign-in result passed in Chromium."),
    ).toBeTruthy();
    expect(card.queryByText("Started the Windows smoke check.")).toBeNull();
    expect(card.getByRole("button", { name: "Move to Done" })).toHaveProperty(
      "disabled",
      false,
    );
    expect(
      card.getByRole("button", { name: /^Ask for a change/ }),
    ).toHaveProperty("disabled", false);
    expect(document.querySelectorAll(".ticket-decision-card")).toHaveLength(1);
    const worker = card.getByRole("region", {
      name: state === "working" ? "Working" : "Interrupted",
    });
    expect(worker.classList.contains("ticket-review-ribbon")).toBe(true);
    expect(worker.textContent).toContain("Compare traces");
    if (unidentified)
      expect(worker.textContent).toContain("Sub-agent unidentified");
  },
);

test("the newest update stays in the card while an agent works", async () => {
  ticket = { ...review, status: "In progress" };
  latest = update("Started the Windows smoke check.");
  render(
    ticketView(vi.fn(), [ticket], undefined, {
      kind: "working",
      agents: [
        {
          id: "trace-worker",
          chat_id: "trace-chat",
          chat_title: "Trace comparison",
          retention: "active",
          harness_name: "Codex",
          title: "Compare traces",
          started_at: latest.reported_at,
          work: {
            id: "check-traces",
            task: "Compare traces",
            state: "working",
            unidentified_sub_agent: false,
          },
        },
      ],
    }),
  );
  const card = within(
    await screen.findByRole("region", { name: "Latest update" }),
  );
  expect(
    await card.findByText("Started the Windows smoke check."),
  ).toBeTruthy();
  expect(card.getByRole("region", { name: "Working" }).textContent).toContain(
    "Compare traces",
  );
});

function evidenceRecord(
  kind: Evidence["kind"],
  name: string,
  value: string,
): Evidence {
  return {
    id: name,
    kind,
    name,
    value,
    created_at: "2026-11-28T03:00:00Z",
    updated_at: "2026-11-28T03:00:00Z",
    editing_agent: null,
  };
}

test("update proof is one line, a check before a pull request", async () => {
  ticket = { ...review, status: "In progress" };
  const pr = evidenceRecord(
    "pull_request",
    "PR #23",
    "https://github.com/example/project/pull/23",
  );
  const checked = evidenceRecord(
    "verification",
    "Regression suite",
    "23 tests passed.",
  );
  const branch = evidenceRecord(
    "branch",
    "Implementation branch",
    "feature/review",
  );
  const commit = evidenceRecord("commit", "Merge commit", "c0ffee");
  evidence = {
    items: [branch, commit, checked, pr],
    total: 4,
    proof: [pr, checked],
  };
  open();
  const group = within(
    await screen.findByRole("group", { name: "Update evidence" }),
  );
  expect(group.queryByRole("link", { name: "PR #23" })).toBeNull();
  const verification = group.getByRole("button", { name: "Regression suite" });
  expect(
    within(verification).getByText("Regression suite · 23 tests passed."),
  ).toBeTruthy();
  fireEvent.click(verification);
  expect(screen.queryByRole("dialog", { name: "Regression suite" })).toBeNull();
  expect(group.queryByRole("button", { name: /evidence$/ })).toBeNull();
});

test("an update without its own proof opens the evidence list", async () => {
  ticket = { ...review, status: "In progress" };
  const commit = evidenceRecord("commit", "Merge commit", "c0ffee");
  evidence = { items: [commit], total: 1, proof: [] };
  open();
  fireEvent.click(await screen.findByRole("button", { name: "+1 evidence" }));
  expect(document.activeElement).toBe(
    screen.getByRole("heading", { name: "Evidence 1" }),
  );
});

test("a successful decision suggests the next In review ticket, wrapping at the end", async () => {
  const select = vi.fn();
  const ahead = { ...review, reference: "T-KQ2" };
  const behind = { ...review, reference: "T-KQ3" };
  const other = { ...review, reference: "T-KQ4", status: "Todo" };
  open(select, [ahead, other, behind, review]);
  fireEvent.click(await screen.findByRole("button", { name: "Move to Done" }));
  const next = await screen.findByRole("link", { name: "Next to review" });
  expect(document.activeElement).toBe(next);
  expect(select).not.toHaveBeenCalled();
  fireEvent.click(next);
  await waitFor(() => expect(select).toHaveBeenCalledWith("T-KQ2"));
});

test("Next to review checks the suggested ticket again before opening it", async () => {
  const select = vi.fn();
  const suggested = { ...review, reference: "T-KQ2" };
  const readQueue = vi
    .fn()
    .mockResolvedValueOnce([review, suggested])
    .mockResolvedValueOnce([]);
  render(ticketView(select, [review, suggested], readQueue));
  fireEvent.click(await screen.findByRole("button", { name: "Move to Done" }));
  const next = await screen.findByRole("link", { name: "Next to review" });
  candidates = [{ ...suggested, status: "Done" }];
  next.focus();
  fireEvent.click(next);
  const stale = await screen.findByText("T-KQ2 is no longer in review");
  expect(document.activeElement).toBe(stale);
  expect(select).not.toHaveBeenCalled();
  expect(screen.queryByRole("link", { name: "Next to review" })).toBeNull();
});

test("Next to review keeps a candidate that re-entered review during the fresh queue read", async () => {
  const select = vi.fn();
  const suggested = { ...review, reference: "T-KQ2" };
  const originalQueue = [review, suggested];
  const readQueue = vi
    .fn()
    .mockResolvedValueOnce(originalQueue)
    .mockImplementationOnce(async () => {
      candidates = [suggested];
      return [suggested];
    });
  render(ticketView(select, originalQueue, readQueue));
  fireEvent.click(await screen.findByRole("button", { name: "Move to Done" }));

  const next = await screen.findByRole("link", { name: "Next to review" });
  candidates = [{ ...suggested, status: "Done" }];
  await act(async () => {
    fireEvent.click(next);
  });
  expect(readQueue).toHaveBeenLastCalledWith(true);
  expect(screen.getByRole("link", { name: "Next to review" })).toBe(next);
  expect(select).not.toHaveBeenCalled();
  fireEvent.click(next);
  await waitFor(() => expect(select).toHaveBeenCalledExactlyOnceWith("T-KQ2"));
});

test("Next to review offers the next eligible ticket and checks it on its own click", async () => {
  const select = vi.fn();
  const suggested = { ...review, reference: "T-KQ2" };
  const later = { ...review, reference: "T-KQ3" };
  const earlier = { ...review, reference: "T-KQ4" };
  const newReview = { ...review, reference: "T-KQ5" };
  const originalQueue = [earlier, review, suggested, later];
  const readQueue = vi
    .fn()
    .mockResolvedValueOnce(originalQueue)
    .mockResolvedValueOnce([earlier, newReview, later])
    .mockResolvedValueOnce([newReview]);
  render(ticketView(select, originalQueue, readQueue));
  fireEvent.click(await screen.findByRole("button", { name: "Move to Done" }));

  const next = await screen.findByRole("link", { name: "Next to review" });
  expect(next.getAttribute("href")).toBe("ticketd://ticket/T-KQ2");
  candidates = [{ ...suggested, status: "Done" }, later, earlier, newReview];
  fireEvent.click(next);
  await waitFor(() =>
    expect(next.getAttribute("href")).toBe("ticketd://ticket/T-KQ3"),
  );
  expect(document.activeElement).toBe(next);
  expect(select).not.toHaveBeenCalled();

  candidates = [{ ...later, trashed: true }, newReview];
  fireEvent.click(next);
  await waitFor(() =>
    expect(next.getAttribute("href")).toBe("ticketd://ticket/T-KQ5"),
  );
  expect(select).not.toHaveBeenCalled();
  fireEvent.click(next);
  await waitFor(() => expect(select).toHaveBeenCalledExactlyOnceWith("T-KQ5"));
  expect(readQueue).toHaveBeenCalledTimes(3);
});

test.each(["replacement link", "queue message", "title field"])(
  "keyboard Retry leaves focus on the %s after a stale candidate",
  async (destination) => {
    const suggested = { ...review, reference: "T-KQ2" };
    const replacement = { ...review, reference: "T-KQ3" };
    const originalQueue = [review, suggested, replacement];
    let finish!: (queue: Ticket[]) => void;
    const freshQueue = new Promise<Ticket[]>((resolve) => (finish = resolve));
    const readQueue = vi
      .fn()
      .mockResolvedValueOnce(originalQueue)
      .mockRejectedValueOnce({ code: "failed", message: "Cannot read queue." })
      .mockReturnValueOnce(freshQueue);
    const user = userEvent.setup();
    render(ticketView(vi.fn(), originalQueue, readQueue));
    fireEvent.click(
      await screen.findByRole("button", { name: "Move to Done" }),
    );
    const next = await screen.findByRole("link", { name: "Next to review" });
    candidates = [{ ...suggested, status: "Done" }];
    fireEvent.click(next);
    const retry = await screen.findByRole("button", { name: "Retry" });
    retry.focus();
    await user.keyboard("{Enter}");
    await waitFor(() => expect(readQueue).toHaveBeenCalledTimes(3));

    const title = screen.getByRole("textbox", { name: "Title" });
    if (destination === "title field") title.focus();
    if (destination === "replacement link") {
      finish([replacement]);
      await waitFor(() =>
        expect(next.getAttribute("href")).toBe("ticketd://ticket/T-KQ3"),
      );
      expect(document.activeElement).toBe(next);
    } else {
      finish([]);
      const message = await screen.findByText("T-KQ2 is no longer in review");
      expect(document.activeElement).toBe(
        destination === "title field" ? title : message,
      );
    }
  },
);

test("a pending review decision preserves focus moved to another control", async () => {
  let finish!: () => void;
  const write = new Promise<void>((resolve) => (finish = resolve));
  const invoke = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    if (command === "change_ticket") await write;
    return invoke(command, args);
  });
  open();
  const move = await screen.findByRole("button", { name: "Move to Done" });
  move.focus();
  fireEvent.click(move);
  await waitFor(() => expect(move.getAttribute("aria-busy")).toBe("true"));
  const title = screen.getByRole("textbox", { name: "Title" });
  title.focus();
  finish();
  expect(await screen.findByText("Nothing else in review")).toBeTruthy();
  expect(document.activeElement).toBe(title);
});

test("decision focus hands off after a request that hid the result clears", async () => {
  let finish!: () => void;
  const write = new Promise<void>((resolve) => (finish = resolve));
  const invoke = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    if (command === "change_ticket") await write;
    return invoke(command, args);
  });
  const queue = [review, { ...review, reference: "T-KQ2" }];
  const select = vi.fn();
  const chat = createMockChatClient({
    chats: [{ chat: chatState({ id: "question", title: "Review question" }) }],
  });
  const page = (request?: TicketAgentState) => (
    <ChatClientContext value={chat}>
      {ticketView(select, queue, undefined, request)}
    </ChatClientContext>
  );
  const view = render(page());
  const move = await screen.findByRole("button", { name: "Move to Done" });
  move.focus();
  fireEvent.click(move);
  await waitFor(() => expect(move.getAttribute("aria-busy")).toBe("true"));
  view.rerender(
    page({
      kind: "request",
      request: "question",
      target: { chatId: "question", retention: "active" },
    }),
  );
  finish();
  await screen.findByText("Moved T-KQ1 to Done");
  expect(
    screen.getByRole("region", { name: "Request from an agent" }),
  ).toBeTruthy();
  expect(screen.queryByRole("link", { name: "Next to review" })).toBeNull();
  view.rerender(page());
  const next = await screen.findByRole("link", { name: "Next to review" });
  expect(document.activeElement).toBe(next);
});

test("the pending approval keeps the exact command and opens the recorded outcome in Activity", async () => {
  const command = "npm run test:desktop -- --project=windows";
  const outcome = "Kept the form open after a rejected retry.";
  const report = update(outcome);
  latest = report;
  const invoke = bridge.invoke.getMockImplementation()!;
  const readReport = vi.fn(() => ({
    id: report.activity_id,
    ticket_id: ticket.id,
    brief: outcome,
    reported_at: report.reported_at,
    updated_at: report.updated_at,
    editing_agent: report.editing_agent,
    supporting_document_id: null,
  }));
  bridge.invoke.mockImplementation((name: string, args?: object) =>
    name === "get_activity" ? readReport() : invoke(name, args),
  );
  const chat = createMockChatClient({
    chats: [
      {
        chat: chatState({ id: "review-chat", title: "Review question" }),
        items: [
          {
            id: "approval",
            at: report.reported_at,
            kind: "request",
            request: "approval",
            title: "Codex wants to run",
            command,
            options: [
              { id: "once", label: "Allow once", approval_scope: "allow_once" },
            ],
            free_text: false,
            state: "pending",
          },
        ],
      },
    ],
  });
  render(
    <ChatClientContext value={chat}>
      {ticketView(vi.fn(), [ticket], undefined, {
        kind: "request",
        request: "approval",
        target: { chatId: "review-chat", retention: "active" },
      })}
    </ChatClientContext>,
  );
  const card = within(
    await screen.findByRole("region", { name: "Request from an agent" }),
  );
  expect(await card.findByText(command)).toBeTruthy();
  expect(card.getByRole("button", { name: "Allow once" })).toBeTruthy();
  expect(card.queryByRole("button", { name: "Move to Done" })).toBeNull();
  fireEvent.click(
    await card.findByRole("button", { name: "View recorded outcome" }),
  );
  await waitFor(() =>
    expect(document.activeElement?.textContent).toContain(outcome),
  );
  expect(bridge.invoke).toHaveBeenCalledWith("get_activity", {
    reference: ticket.reference,
    id: report.activity_id,
  });
  expect(card.getByText(command)).toBeTruthy();
});

test("a failed queue read leaves the review decision available and reports the failure", async () => {
  const readReviewQueue = vi
    .fn()
    .mockRejectedValue(new Error("Queue unavailable"));
  render(ticketView(vi.fn(), [ticket], readReviewQueue));
  fireEvent.click(await screen.findByRole("button", { name: "Move to Done" }));
  const card = within(await screen.findByRole("region", { name: "Done" }));
  expect(card.queryByText("Nothing else in review")).toBeNull();
  expect(document.activeElement).toBe(
    card.getByText("Couldn't check what else is in review"),
  );
});

test("the shortcut skips a text field and a decision picks the later review before wrapping", async () => {
  const select = vi.fn();
  const earlier = { ...review, reference: "T-KQ2" };
  const later = { ...review, reference: "T-KQ3" };
  const todo = { ...review, reference: "T-KQ4", status: "Todo" };
  open(select, [earlier, review, todo, later]);
  const shortcut = {
    key: "Enter",
    ...(isMacPlatform() ? { metaKey: true } : { ctrlKey: true }),
  };
  fireEvent.keyDown(screen.getByRole("textbox", { name: "Title" }), shortcut);
  expect(
    bridge.invoke.mock.calls.some(([command]) => command === "change_ticket"),
  ).toBe(false);
  fireEvent.keyDown(
    screen.getByRole("heading", { name: "Ready for review" }),
    shortcut,
  );
  fireEvent.click(await screen.findByRole("link", { name: "Next to review" }));
  await waitFor(() => expect(select).toHaveBeenCalledWith("T-KQ3"));
});

test("a rejected write keeps the report and Retry repeats the same decision", async () => {
  writeFailure = "failed";
  open();
  fireEvent.click(await screen.findByRole("button", { name: "Move to Done" }));
  expect(await screen.findByText(/Couldn't move T-KQ1 to Done/)).toBeTruthy();
  expect(screen.getByRole("region", { name: "Ready for review" })).toBeTruthy();
  const first = bridge.invoke.mock.calls.find(
    ([command]) => command === "change_ticket",
  )?.[1];
  writeFailure = null;
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  expect(await screen.findByRole("region", { name: "Done" })).toBeTruthy();
  expect(
    bridge.invoke.mock.calls
      .filter(([command]) => command === "change_ticket")
      .at(-1)?.[1],
  ).toEqual(first);
});

test("the write refuses when the ticket was moved elsewhere first", async () => {
  open();
  const move = await screen.findByRole("button", { name: "Move to Done" });
  ticket = { ...review, status: "In progress" };
  fireEvent.click(move);
  expect(
    await screen.findByText(/changed elsewhere since it was loaded/),
  ).toBeTruthy();
  expect(
    await screen.findByRole("region", { name: "Latest update" }),
  ).toBeTruthy();
  expect(screen.queryByText("Moved T-KQ1 to Done")).toBeNull();
});

test("a GitHub-owned review opens at its source", async () => {
  const url = "https://github.com/acme/api/issues/98";
  ticket = {
    ...review,
    source: {
      provider: "github",
      provider_name: "GitHub",
      place: "acme/api",
      number: "#98",
      status_choices: ["Todo", "In progress", "In review"],
      id: "42",
      locator: "acme/api#98",
      display: "acme/api#98",
      url,
      origin: "imported",
      ownership: "external",
      state: { category: "open", name: "Open" },
      closure_unrecognized: false,
      last_refreshed_at: null,
      last_attempt_at: null,
      last_error: null,
      content_locked: true,
      status_locked: false,
      duplicate_target: null,
    },
  };
  open();
  const card = within(
    await screen.findByRole("region", { name: "Ready for review" }),
  );
  expect(
    card.getByRole("link", { name: "Open on GitHub" }).getAttribute("href"),
  ).toBe(url);
  expect(card.queryByRole("button", { name: "Move to Done" })).toBeNull();
  fireEvent.click(card.getByRole("button", { name: /^Ask for a change/ }));
  expect(await card.findByText("Not posted to GitHub")).toBeTruthy();
});

test("the review names open blockers and opens the same list as the context line", async () => {
  ticket = {
    ...review,
    prerequisites: [
      {
        reference: "T-KQ2",
        title: "Waiting for artwork",
        status: "Todo",
        trashed: false,
        unresolved: true,
      },
      {
        reference: "T-KQ3",
        title: "Final copy",
        status: "Done",
        trashed: false,
        unresolved: false,
      },
    ],
  };
  const select = vi.fn();
  open(select);
  const card = within(
    await screen.findByRole("region", { name: "Ready for review" }),
  );
  fireEvent.click(card.getByRole("button", { name: "1 blocker still open" }));
  const blockers = within(
    await screen.findByRole("dialog", { name: "Blockers" }),
  );
  expect(blockers.getByText("1 of 2 still open")).toBeTruthy();
  fireEvent.click(
    blockers.getByRole("button", { name: /Waiting for artwork/ }),
  );
  expect(select).toHaveBeenCalledWith("T-KQ2");
});

test("Move to Done stays the main button while blockers are open, and says so", async () => {
  const signal = fakeChangeSignal();
  ticket = {
    ...review,
    prerequisites: [
      {
        reference: "T-KQ2",
        title: "Waiting for artwork",
        status: "Todo",
        trashed: false,
        unresolved: true,
      },
    ],
  };
  render(ticketView(vi.fn(), [ticket], async () => [ticket], null, signal));

  const card = within(
    await screen.findByRole("region", { name: "Ready for review" }),
  );
  expect(
    card
      .getByRole("button", { name: "Move to Done" })
      .getAttribute("data-variant"),
  ).toBe("default");
  expect(
    card.getByRole("button", { name: "1 blocker still open" }),
  ).toBeTruthy();

  ticket = {
    ...ticket,
    prerequisites: [
      {
        ...ticket.prerequisites[0]!,
        status: "Done",
        unresolved: false,
      },
    ],
  };
  act(() => {
    signal.change();
  });

  await waitFor(() =>
    expect(
      card
        .getByRole("button", { name: "Move to Done" })
        .getAttribute("data-variant"),
    ).toBe("default"),
  );
  expect(
    card.queryByRole("button", { name: "1 blocker still open" }),
  ).toBeNull();
});

test("Ask for a change keeps its draft after Escape and reopening, then sends and offers Undo", async () => {
  const select = vi.fn();
  const queued = [ticket, { ...review, reference: "T-KQ2" }];
  const view = open(select, queued);
  const report = await screen.findByRole("heading", {
    name: "Ready for review",
  });
  fireEvent.keyDown(report, { key: "b" });
  const field = await screen.findByRole("textbox", {
    name: "What needs to change?",
  });
  expect(document.activeElement).toBe(field);
  expect(field.getAttribute("placeholder")).toBe("What needs to change?");
  expect(
    await screen.findByText("Moves the ticket to In progress"),
  ).toBeTruthy();
  fireEvent.change(field, { target: { value: "Handle a narrow window." } });
  fireEvent.keyDown(field, { key: "Escape" });
  const sendBack = screen.getByRole("button", { name: /^Ask for a change/ });
  expect(document.activeElement).toBe(sendBack);
  expect(
    screen.queryByRole("textbox", { name: "What needs to change?" }),
  ).toBeNull();
  view.unmount();
  open(select, queued);
  fireEvent.click(
    await screen.findByRole("button", { name: /^Ask for a change/ }),
  );
  const reopened = await screen.findByRole<HTMLTextAreaElement>("textbox", {
    name: "What needs to change?",
  });
  expect(reopened.value).toBe("Handle a narrow window.");
  await screen.findByRole("button", { name: SEND_BACK_LABEL });
  fireEvent.keyDown(reopened, {
    key: "Enter",
    [isMacPlatform() ? "metaKey" : "ctrlKey"]: true,
  });
  const sent = await screen.findByRole("region", { name: "Change requested" });
  expect(
    within(sent).getByText("This review has no credited Chat."),
  ).toBeTruthy();
  expect(within(sent).getByText("Handle a narrow window.")).toBeTruthy();
  expect(document.activeElement).toBe(
    within(sent).getByRole("link", { name: "Next to review" }),
  );
  expect(select).not.toHaveBeenCalled();
  expect(
    screen.getByText("Asked for a change on T-KQ1 · In progress"),
  ).toBeTruthy();
  const send = bridge.invoke.mock.calls.find(
    ([command]) => command === "send_back",
  );
  expect(send?.[1]).toEqual({
    reference: "T-KQ1",
    brief: "Handle a narrow window.",
    expectedStatusHistoryNumber: 7,
    requestId: expect.any(String),
  });
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  expect(
    await screen.findByRole("region", { name: "Ready for review" }),
  ).toBeTruthy();
  expect(bridge.invoke).toHaveBeenCalledWith("undo_send_back", {
    reference: "T-KQ1",
    sendRequestId: send?.[1].requestId,
    requestId: expect.any(String),
  });
});

test("Next to review keeps focus when motion resumes after a keyboard Ask for a change", async () => {
  const queued = [ticket, { ...review, reference: "T-KQ2" }];
  const select = vi.fn();
  const restore = applyTokens({ ...rootTokens, ...instantTokens });
  try {
    const view = open(select, queued);
    fireEvent.click(
      await screen.findByRole("button", { name: /^Ask for a change/ }),
    );
    const field = await screen.findByRole("textbox", {
      name: "What needs to change?",
    });
    fireEvent.change(field, { target: { value: "Please verify the retry." } });
    await screen.findByRole("button", { name: SEND_BACK_LABEL });
    fireEvent.keyDown(field, {
      key: "Enter",
      [isMacPlatform() ? "metaKey" : "ctrlKey"]: true,
    });
    const next = await screen.findByRole("link", { name: "Next to review" });
    expect(document.activeElement).toBe(next);

    applyTokens(rootTokens);
    view.rerender(ticketView(select, queued));
    expect(document.activeElement).toBe(next);
    expect(screen.getByText("Please verify the retry.")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Undo" })).toBeTruthy();
  } finally {
    restore();
  }
});

test("a failed Ask for a change keeps the draft and Retry repeats the same write", async () => {
  writeFailure = "failed";
  open();
  fireEvent.click(
    await screen.findByRole("button", { name: /^Ask for a change/ }),
  );
  const field = await screen.findByRole<HTMLTextAreaElement>("textbox", {
    name: "What needs to change?",
  });
  fireEvent.change(field, { target: { value: "Add one more example." } });
  fireEvent.click(await screen.findByRole("button", { name: SEND_BACK_LABEL }));
  const retry = await screen.findByRole("button", { name: "Retry" });
  expect(field.value).toBe("Add one more example.");
  writeFailure = null;
  fireEvent.click(retry);
  await screen.findByRole("region", { name: "Change requested" });
  const writes = bridge.invoke.mock.calls.filter(
    ([command]) => command === "send_back",
  );
  expect(writes).toHaveLength(2);
  expect(writes[0]).toEqual(writes[1]);
});

test("Retry keeps the original review queue when a committed Ask for a change note only adds whitespace", async () => {
  const earlier = { ...review, reference: "T-KQ2" };
  const later = { ...review, reference: "T-KQ3" };
  const originalQueue = [earlier, review, later];
  const readQueue = vi.fn(async () =>
    ticket.status === "In review" ? originalQueue : [earlier, later],
  );
  const invoke = bridge.invoke.getMockImplementation()!;
  let lostReply = false;
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    if (command !== "send_back") return invoke(command, args);
    if (lostReply) return ticket;
    await invoke(command, args);
    lostReply = true;
    throw { code: "failed", message: "The reply was lost." };
  });
  render(ticketView(vi.fn(), originalQueue, readQueue));
  fireEvent.click(
    await screen.findByRole("button", { name: /^Ask for a change/ }),
  );
  const field = screen.getByRole("textbox", { name: "What needs to change?" });
  fireEvent.change(field, { target: { value: "Add one more example." } });
  fireEvent.click(await screen.findByRole("button", { name: SEND_BACK_LABEL }));
  const retry = await screen.findByRole("button", { name: "Retry" });
  fireEvent.change(field, { target: { value: "Add one more example. " } });
  fireEvent.click(retry);

  const decision = within(
    await screen.findByRole("region", { name: "Change requested" }),
  );
  expect(
    decision.getByRole("link", { name: "Next to review" }).getAttribute("href"),
  ).toBe("ticketd://ticket/T-KQ3");
  const writes = bridge.invoke.mock.calls.filter(
    ([command]) => command === "send_back",
  );
  expect(writes).toHaveLength(2);
  expect(writes[0]).toEqual(writes[1]);
  expect(readQueue).toHaveBeenCalledTimes(1);
});

test("Retry sends the edited Ask for a change draft with a new request ID", async () => {
  writeFailure = "failed";
  open();
  fireEvent.click(
    await screen.findByRole("button", { name: /^Ask for a change/ }),
  );
  const field = screen.getByRole("textbox", { name: "What needs to change?" });
  fireEvent.change(field, { target: { value: "First reason" } });
  fireEvent.click(await screen.findByRole("button", { name: SEND_BACK_LABEL }));
  const retry = await screen.findByRole("button", { name: "Retry" });
  fireEvent.change(field, { target: { value: "Revised reason" } });

  writeFailure = null;
  fireEvent.click(retry);
  const decision = within(
    await screen.findByRole("region", { name: "Change requested" }),
  );
  expect(decision.getByText("Revised reason")).toBeTruthy();
  const writes = bridge.invoke.mock.calls.filter(
    ([command]) => command === "send_back",
  );
  expect(writes).toHaveLength(2);
  expect(writes[1]?.[1]).toMatchObject({ brief: "Revised reason" });
  expect(writes[1]?.[1].requestId).not.toBe(writes[0]?.[1].requestId);
});

test("Retry does not send the older saved Ask for a change note when the edited draft cannot be saved", async () => {
  writeFailure = "failed";
  open();
  fireEvent.click(
    await screen.findByRole("button", { name: /^Ask for a change/ }),
  );
  const field = screen.getByRole<HTMLTextAreaElement>("textbox", {
    name: "What needs to change?",
  });
  fireEvent.change(field, { target: { value: "First reason" } });
  fireEvent.click(await screen.findByRole("button", { name: SEND_BACK_LABEL }));
  const retry = await screen.findByRole("button", { name: "Retry" });

  const storage = vi
    .spyOn(Storage.prototype, "setItem")
    .mockImplementation(() => {
      throw new DOMException("Storage is full", "QuotaExceededError");
    });
  try {
    fireEvent.change(field, { target: { value: "Revised reason" } });
    writeFailure = null;
    fireEvent.click(retry);
    expect(
      await screen.findByText(/Couldn't save the Ask for a change note/),
    ).toBeTruthy();
    expect(field.value).toBe("Revised reason");
    expect(ticket.status).toBe("In review");
    expect(
      bridge.invoke.mock.calls.filter(([command]) => command === "send_back"),
    ).toHaveLength(1);
  } finally {
    storage.mockRestore();
  }
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  const decision = within(
    await screen.findByRole("region", { name: "Change requested" }),
  );
  expect(decision.getByText("Revised reason")).toBeTruthy();
  const writes = bridge.invoke.mock.calls.filter(
    ([command]) => command === "send_back",
  );
  expect(writes).toHaveLength(2);
  expect(writes[1]?.[1]).toMatchObject({ brief: "Revised reason" });
  expect(writes[1]?.[1].requestId).not.toBe(writes[0]?.[1].requestId);
});

test("Ask for a change refreshes a ticket that left review without posting its draft", async () => {
  open();
  fireEvent.click(
    await screen.findByRole("button", { name: /^Ask for a change/ }),
  );
  const field = await screen.findByRole("textbox", {
    name: "What needs to change?",
  });
  fireEvent.change(field, { target: { value: "Use a shorter title." } });
  const submit = await screen.findByRole("button", { name: SEND_BACK_LABEL });
  ticket = { ...ticket, status: "In progress" };
  fireEvent.click(submit);
  const latest = await screen.findByRole("region", { name: "Latest update" });
  expect(within(latest).getByText("Implemented the rail.")).toBeTruthy();
  expect(screen.queryByRole("region", { name: "Change requested" })).toBeNull();
});

test.each(["Move to Done", "Ask for a change"])(
  "%s does not decide a newer review the person did not see",
  async (action) => {
    open();
    let button = await screen.findByRole("button", { name: action });
    if (action === "Ask for a change") {
      fireEvent.click(button);
      fireEvent.change(
        screen.getByRole("textbox", { name: "What needs to change?" }),
        { target: { value: "A change requested in the earlier review." } },
      );
      button = await screen.findByRole("button", { name: SEND_BACK_LABEL });
    }
    ticket = { ...ticket, title: "A new review", status_history_number: 10 };
    fireEvent.click(button);

    expect(await screen.findByText(/It changed elsewhere/)).toBeTruthy();
    expect(ticket.status).toBe("In review");
    expect(screen.getByRole("heading", { name: "A new review" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
  },
);

test("a saved Ask for a change note can be submitted in a new review with a new request", async () => {
  ticket = { ...review, status_history_number: 10 };
  const brief = "Please verify keyboard focus.";
  localStorage.setItem(
    "ticketd:send-back:review",
    JSON.stringify({ brief, requestId: "first-review", reviewNumber: 7 }),
  );
  open();
  fireEvent.click(
    await screen.findByRole("button", { name: /^Ask for a change/ }),
  );
  expect(
    screen.getByRole<HTMLTextAreaElement>("textbox", {
      name: "What needs to change?",
    }).value,
  ).toBe(brief);
  fireEvent.click(await screen.findByRole("button", { name: SEND_BACK_LABEL }));
  await screen.findByRole("region", { name: "Change requested" });
  const write = bridge.invoke.mock.calls.find(
    ([command]) => command === "send_back",
  );
  expect(write?.[1]).toMatchObject({ brief, expectedStatusHistoryNumber: 10 });
  expect(write?.[1].requestId).not.toBe("first-review");
});

test("Retry does not show an older Ask for a change as a decision in the current review", async () => {
  const invoke = bridge.invoke.getMockImplementation()!;
  const replay = vi.fn();
  const receipts = new Map<string, Ticket>();
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    if (command !== "send_back") return invoke(command, args);
    const key = JSON.stringify(args);
    const receipt = receipts.get(key);
    if (receipt) {
      replay(args);
      return receipt;
    }
    receipts.set(key, await invoke(command, args));
    ticket = { ...review, status_history_number: 10 };
    throw { code: "failed", message: "Reply interrupted after commit." };
  });
  open();
  fireEvent.click(
    await screen.findByRole("button", { name: /^Ask for a change/ }),
  );
  fireEvent.change(
    screen.getByRole("textbox", { name: "What needs to change?" }),
    { target: { value: "Feedback for the previous review." } },
  );
  fireEvent.click(await screen.findByRole("button", { name: SEND_BACK_LABEL }));
  fireEvent.click(await screen.findByRole("button", { name: "Retry" }));
  expect(await screen.findByText(/It changed elsewhere/)).toBeTruthy();
  const writes = bridge.invoke.mock.calls.filter(
    ([command]) => command === "send_back",
  );
  expect(writes).toHaveLength(2);
  expect(writes[0]?.[1]).toEqual({
    reference: "T-KQ1",
    brief: "Feedback for the previous review.",
    expectedStatusHistoryNumber: 7,
    requestId: expect.any(String),
  });
  expect(writes[1]).toEqual(writes[0]);
  expect(replay).toHaveBeenCalledExactlyOnceWith(writes[0]?.[1]);
  expect(
    screen.queryByText("Asked for a change on T-KQ1 · In progress"),
  ).toBeNull();
  expect(screen.queryByRole("region", { name: "Change requested" })).toBeNull();
  expect(ticket.status).toBe("In review");
});

test.each(["add menu", "blockers popover"])(
  "B opens the blocker picker inside the %s on a ticket in review",
  async (surface) => {
    ticket = {
      ...review,
      prerequisites: [
        {
          reference: "T-KQ2",
          title: "Waiting for artwork",
          status: "Todo",
          trashed: false,
          unresolved: true,
        },
      ],
    };
    open();
    await screen.findByRole("button", { name: /^Ask for a change/ });
    if (surface === "add menu") {
      fireEvent.keyDown(
        screen.getByRole("button", { name: "Add ticket property" }),
        { key: "Enter" },
      );
      fireEvent.keyDown(
        await screen.findByRole("menuitem", { name: "Blocked by…" }),
        { key: "b" },
      );
    } else {
      fireEvent.click(
        await screen.findByRole("button", { name: "1 blocker still open" }),
      );
      const blockers = within(
        await screen.findByRole("dialog", { name: "Blockers" }),
      );
      fireEvent.keyDown(
        blockers.getByRole("button", { name: "Add a blocker" }),
        { key: "b" },
      );
    }
    expect(
      await screen.findByRole("dialog", { name: "Link a ticket" }),
    ).toBeTruthy();
    expect(
      screen.queryByRole("textbox", { name: "What needs to change?" }),
    ).toBeNull();
  },
);

test("Ask for a change retries a failed Chat handoff without writing the review again", async () => {
  const invoke = bridge.invoke.getMockImplementation()!;
  const statusRead = vi
    .fn()
    .mockRejectedValueOnce({
      code: "busy",
      message: "Status read interrupted.",
    })
    .mockResolvedValue({
      status: { kind: "sent", chat_id: "review-chat" },
      problem: null,
      can_retry: false,
    });
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    if (command === "retry_review_handoff")
      return {
        status: { kind: "queued", chat_id: "review-chat" },
        problem: null,
        can_retry: false,
      };
    if (command === "review_handoff_status") return statusRead();
    const response = await invoke(command, args);
    if (command === "undo_send_back")
      return { ...response, notified_chat_id: "review-chat" };
    if (command === "send_back")
      return {
        ...response,
        review_delivery: {
          status: null,
          problem: "The Chat host was unavailable.",
          can_retry: true,
        },
      };
    return response;
  });

  open(vi.fn());
  fireEvent.click(
    await screen.findByRole("button", { name: /^Ask for a change/ }),
  );
  fireEvent.change(
    screen.getByRole("textbox", { name: "What needs to change?" }),
    {
      target: { value: "Handle a narrow window." },
    },
  );
  fireEvent.click(await screen.findByRole("button", { name: SEND_BACK_LABEL }));

  const card = within(
    await screen.findByRole("region", { name: "Change requested" }),
  );
  expect(card.getByRole("alert").textContent).toContain("Chat needs attention");
  expect(card.getByText("Handle a narrow window.")).toBeTruthy();
  const retry = card.getByRole("button", { name: "Retry Chat handoff" });
  retry.focus();
  fireEvent.click(retry);

  expect(await card.findByText("Feedback queued for Chat")).toBeTruthy();
  expect(document.activeElement).toBe(
    card.getByRole("button", { name: "Open Chat" }),
  );
  expect(await card.findByText("Feedback delivered to Chat")).toBeTruthy();
  expect(statusRead).toHaveBeenCalledTimes(2);
  const writes = bridge.invoke.mock.calls.filter(
    ([command]) => command === "send_back",
  );
  expect(writes).toHaveLength(1);
  expect(
    bridge.invoke.mock.calls.filter(
      ([command]) => command === "retry_review_handoff",
    ),
  ).toEqual([
    [
      "retry_review_handoff",
      { reference: "T-KQ1", sendRequestId: writes[0]?.[1].requestId },
    ],
  ]);

  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  const restored = await screen.findByText(
    "Restored T-KQ1 to In review. The Chat may already have received the feedback.",
  );
  const confirmation = within(restored.closest('[role="status"]')!);
  expect(confirmation.getByRole("button", { name: "Open Chat" })).toBeTruthy();
});

test("Undo restores the review when Chat delivery cannot be confirmed", async () => {
  const invoke = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    const response = await invoke(command, args);
    return command === "undo_send_back"
      ? { ...response, delivery_unconfirmed: true }
      : response;
  });
  open();
  fireEvent.click(
    await screen.findByRole("button", { name: /^Ask for a change/ }),
  );
  fireEvent.change(
    screen.getByRole("textbox", { name: "What needs to change?" }),
    { target: { value: "Handle a narrow window." } },
  );
  fireEvent.click(await screen.findByRole("button", { name: SEND_BACK_LABEL }));
  fireEvent.click(await screen.findByRole("button", { name: "Undo" }));

  expect(
    await screen.findByRole("region", { name: "Ready for review" }),
  ).toBeTruthy();
  expect(
    await screen.findByText(
      "Restored T-KQ1 to In review. Chat delivery could not be confirmed.",
    ),
  ).toBeTruthy();
});

test("InspectingChatId suppresses redundant self-Chat Open Chat card while preserving other Chats", async () => {
  const selfAgent = ticketAgentFixtures().one[0]!;
  const sameChatAgent: TicketAgentState = {
    kind: "working",
    agents: [
      {
        ...selfAgent,
        chat_id: "chat-self",
        chat_title: "Working on T-KQ1",
        retention: "active",
        work: {
          id: "w1",
          task: "Editing tests",
          state: "working",
          unidentified_sub_agent: false,
        },
      },
    ],
  };

  const view = render(
    <InspectingChatId.Provider value="chat-self">
      {ticketView(vi.fn(), [ticket], async () => [ticket], sameChatAgent)}
    </InspectingChatId.Provider>,
  );
  await screen.findByRole("region", { name: "Ready for review" });
  expect(screen.queryByRole("button", { name: "Open Chat" })).toBeNull();
  expect(screen.queryByRole("region", { name: "Working" })).toBeNull();

  view.rerender(
    <InspectingChatId.Provider value="different-chat">
      {ticketView(vi.fn(), [ticket], async () => [ticket], sameChatAgent)}
    </InspectingChatId.Provider>,
  );
  expect(await screen.findByRole("button", { name: "Open Chat" })).toBeTruthy();

  // Mixed-chat state preserves another Chat's work and hides self-Chat rows/Open Chat.
  const mixedChatAgent: TicketAgentState = {
    kind: "working",
    agents: [
      ...sameChatAgent.agents,
      {
        ...selfAgent,
        id: "chat-other",
        chat_id: "chat-other",
        chat_title: "Other Chat",
        model: null,
        harness_name: "Parallel investigator",
        retention: "active",
        work: {
          id: "w2",
          task: "Auditing auth tokens",
          state: "working",
          unidentified_sub_agent: false,
        },
      },
    ],
  };
  view.rerender(
    <InspectingChatId.Provider value="chat-self">
      {ticketView(vi.fn(), [ticket], async () => [ticket], mixedChatAgent)}
    </InspectingChatId.Provider>,
  );
  const workingCard = await screen.findByRole("region", { name: "Working" });
  expect(
    within(workingCard).queryByRole("button", { name: "Open Chat" }),
  ).toBeNull();
  expect(
    within(workingCard).getByRole("button", { name: "Parallel investigator" }),
  ).toBeTruthy();
  expect(within(workingCard).getByText("Auditing auth tokens")).toBeTruthy();
});

test("InspectingChatId suppresses TicketAgentHeader cue only when state belongs solely to inspectingChatId", async () => {
  const { TicketAgentHeader } = await import("./TicketAgent");
  const selfAgent = ticketAgentFixtures().one[0]!;
  const requestSelf: TicketAgentState = {
    kind: "request",
    request: "approval",
    target: { chatId: "chat-self", retention: "active" },
    agent: { ...selfAgent, id: "chat-self", chat_id: "chat-self" },
  };
  const requestOther: TicketAgentState = {
    kind: "request",
    request: "approval",
    target: { chatId: "chat-other", retention: "active" },
    agent: { ...selfAgent, id: "chat-other", chat_id: "chat-other" },
  };
  const providerValue = (state: TicketAgentState) => ({
    reference: ticket.reference,
    ready: true,
    openedWithCard: false,
    state,
    reportUnknownAnswer: vi.fn(),
    update: null,
  });

  const view = render(
    <InspectingChatId.Provider value="chat-self">
      <AgentContext.Provider value={providerValue(requestSelf)}>
        <TicketAgentHeader reference={ticket.reference} />
      </AgentContext.Provider>
    </InspectingChatId.Provider>,
  );
  expect(screen.queryByRole("button", { name: "Review request" })).toBeNull();

  view.rerender(
    <InspectingChatId.Provider value="chat-self">
      <AgentContext.Provider value={providerValue(requestOther)}>
        <TicketAgentHeader reference={ticket.reference} />
      </AgentContext.Provider>
    </InspectingChatId.Provider>,
  );
  expect(
    await screen.findByRole("button", { name: "Review request" }),
  ).toBeTruthy();
});

test("Decision card footer keeps both full and compact 1/2 acceptance labels and carries meta into Ask for a change", async () => {
  open();
  const card = within(
    await screen.findByRole("region", { name: "Ready for review" }),
  );
  const acceptanceBtn = card.getByRole("button", { name: "Acceptance 1 of 2" });
  expect(
    acceptanceBtn
      .closest('[data-slot="card-footer"]')
      ?.getAttribute("data-size"),
  ).toBe("tray");
  expect(
    acceptanceBtn.querySelector(".ticket-acceptance-long")?.textContent,
  ).toBe("Acceptance 1 of 2");
  expect(
    acceptanceBtn.querySelector(".ticket-acceptance-short")?.textContent,
  ).toBe("1/2");

  fireEvent.click(card.getByRole("button", { name: /^Ask for a change/ }));
  const sendBackAcceptance = await card.findByRole("button", {
    name: "Acceptance 1 of 2",
  });
  expect(
    sendBackAcceptance.querySelector(".ticket-acceptance-short")?.textContent,
  ).toBe("1/2");
  const reason = card.getByRole("textbox", { name: "What needs to change?" });
  expect(document.activeElement).toBe(reason);
  fireEvent.change(reason, { target: { value: "Check the retry." } });
  fireEvent.keyDown(reason, { key: "Escape" });
  expect(document.activeElement).toBe(
    card.getByRole("button", { name: /^Ask for a change/ }),
  );
});

test("configured review uses the outcome names and keeps words when the destination changes", async () => {
  const signal = fakeChangeSignal();
  const step = {
    id: "review-step",
    name: "Human review",
    kind: "In review" as const,
    color: "neutral" as const,
    start: false,
    default: true,
  };
  const onward = {
    id: "done",
    name: "Done",
    kind: "Done" as const,
    color: "green" as const,
  };
  const back = {
    id: "fix",
    name: "Fixing",
    kind: "In progress" as const,
    color: "neutral" as const,
  };
  const outcomes = [
    {
      id: "accept",
      name: "Verified",
      to: { kind: "step" as const, id: onward.id },
    },
    {
      id: "return",
      name: "Needs another look",
      to: { kind: "step" as const, id: back.id },
    },
  ];
  const place: NonNullable<Ticket["place"]> = {
    workflow: { id: "bugs", name: "Bug fixing" },
    ticket_type: null,
    step: { ...step, outcomes },
    visit: { id: "visit-1", since: "2027-01-01T12:00:00Z" },
    ways: [
      {
        outcome: "accept",
        name: "Verified",
        to: onward,
        way: "end",
        instead: false,
        basis: "a",
      },
      {
        outcome: "return",
        name: "Needs another look",
        to: back,
        way: "back",
        instead: false,
        basis: "b",
      },
    ],
  };
  ticket = { ...review, place };
  const invoke = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    if (command !== "decide_step") return invoke(command, args);
    latest = update("Please show the failed check.");
    ticket = {
      ...review,
      status: "In progress",
      status_history_number: 8,
      project_status: {
        id: "reproduce",
        name: "Reproducing",
        color: "neutral",
      },
    };
    return { ticket, decision_id: "result" };
  });
  render(ticketView(vi.fn(), [ticket], undefined, null, signal));
  expect(await screen.findByRole("button", { name: "Verified" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Needs another look" }));
  const words = screen.getByRole("textbox", {
    name: "What needs to change?",
  }) as HTMLTextAreaElement;
  fireEvent.change(words, {
    target: { value: "Please show the failed check." },
  });

  ticket = {
    ...ticket,
    place: {
      ...place,
      ways: place.ways!.map((way) =>
        way.outcome === "return"
          ? {
              ...way,
              basis: "new-b",
              to: { ...back, id: "reproduce", name: "Reproducing" },
            }
          : way,
      ),
    },
  };
  await act(async () => signal.change());
  expect(
    await screen.findByText(
      "The outcome changed. Review where it leads before sending.",
    ),
  ).toBeTruthy();
  expect(words.value).toBe("Please show the failed check.");
  fireEvent.click(
    screen.getByRole("button", { name: "Needs another look · Reproducing" }),
  );
  await screen.findByText("Change requested · Reproducing");
  expect(bridge.invoke).toHaveBeenCalledWith("decide_step", {
    reference: review.reference,
    visit: "visit-1",
    outcome: "return",
    basis: "new-b",
    words: "Please show the failed check.",
    requestId: expect.any(String),
  });
});

test("the Next group pauses a ticket and Answer returns it to the given step", async () => {
  const todo = {
    id: "triage",
    name: "Needs triage",
    kind: "Todo" as const,
    color: "neutral" as const,
    start: true,
    default: true,
  };
  const waiting = {
    id: "3e080ae5-dc6d-57cf-af73-01430aa6bbdb",
    name: "Needs info",
    kind: "Todo" as const,
    color: "neutral" as const,
    start: false,
    default: false,
  };
  const outcome = {
    id: "ask",
    name: "Ask the reporter",
    to: { kind: "needs_info" as const },
  };
  const place: NonNullable<Ticket["place"]> = {
    workflow: { id: "bugs", name: "Bug fixing" },
    ticket_type: null,
    step: { ...todo, outcomes: [outcome], only_outcomes: true },
    visit: { id: "triage-visit", since: "2027-01-01T12:00:00Z" },
    ways: [
      {
        outcome: "ask",
        name: "Ask the reporter",
        to: waiting,
        way: "pause",
        instead: false,
        basis: "pause-basis",
      },
    ],
  };
  ticket = { ...review, status: "Todo", place, project_status: todo };
  const invoke = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    if (command !== "decide_step") return invoke(command, args);
    const { outcome } = args as { outcome: string | null };
    ticket = {
      ...ticket,
      status_history_number: outcome ? 8 : 9,
      place: outcome
        ? {
            ...place,
            step: waiting,
            visit: { id: "waiting-visit", since: "2027-01-01T12:05:00Z" },
            ways: [],
            returns_to: todo,
            decision_basis: "answer-basis",
          }
        : place,
      project_status: outcome ? waiting : todo,
    };
    return { ticket, decision_id: outcome ? "paused" : "answered" };
  });
  open();
  fireEvent.click(
    await screen.findByRole("button", { name: "Status: Needs triage" }),
  );
  const choices = await screen.findByRole("dialog", { name: "Status choices" });
  expect(within(choices).getByText("Next")).toBeTruthy();
  expect(
    within(choices)
      .getByRole("option", { name: /Done/ })
      .getAttribute("aria-disabled"),
  ).toBe("true");
  expect(
    within(choices)
      .getByRole("option", { name: "Canceled" })
      .getAttribute("aria-disabled"),
  ).not.toBe("true");
  expect(
    within(choices)
      .getByRole("option", { name: "Mark as duplicate…" })
      .getAttribute("aria-disabled"),
  ).not.toBe("true");
  fireEvent.click(within(choices).getByText("Ask the reporter"));
  await screen.findByRole("button", { name: "Status: Needs info" });
  const form = within(
    await screen.findByRole("region", { name: "Waits for your answer" }),
  );
  // Whoever asked goes on with the answer.
  expect(
    await form.findByText("Goes back to Needs triage, where codex goes on"),
  ).toBeTruthy();
  fireEvent.change(form.getByRole("textbox", { name: "Your answer" }), {
    target: { value: "Windows 11, with short names too." },
  });
  fireEvent.click(form.getByRole("button", { name: "Answer" }));
  await screen.findByRole("button", { name: "Status: Needs triage" });
  expect(
    screen.queryByRole("region", { name: "Waits for your answer" }),
  ).toBeNull();
  expect(bridge.invoke).toHaveBeenCalledWith("decide_step", {
    reference: review.reference,
    visit: "waiting-visit",
    outcome: null,
    basis: "answer-basis",
    words: "Windows 11, with short names too.",
    requestId: expect.any(String),
  });
});

test.each([true, false])(
  "distinguishes a confirmed fallback from an unresolved Answer return (%s)",
  async (resolved) => {
    const waiting = {
      id: "3e080ae5-dc6d-57cf-af73-01430aa6bbdb",
      name: "Needs info",
      kind: "Todo" as const,
      color: "neutral" as const,
      start: false,
      default: false,
    };
    ticket = {
      ...review,
      status: "Todo",
      project_status: waiting,
      place: {
        workflow: { id: "bugs", name: "Bug fixing" },
        ticket_type: null,
        step: waiting,
        visit: { id: "waiting-visit", since: "2027-01-01T12:05:00Z" },
        ...(resolved && {
          returns_to: { ...waiting, id: "triage", name: "Needs triage" },
          returns_instead: true,
          decision_basis: "fallback-basis",
        }),
      },
    };
    open();
    const card = within(
      await screen.findByRole("region", { name: "Waits for your answer" }),
    );
    if (resolved) {
      expect(
        card.getByText("The original step is no longer available."),
      ).toBeTruthy();
      expect(card.getByText("Goes to Needs triage instead")).toBeTruthy();
      expect(card.getByRole("button", { name: "Answer" })).toBeTruthy();
    } else {
      expect(
        card.getByText("Waiting for the return step to sync."),
      ).toBeTruthy();
      expect(card.queryByRole("button", { name: "Answer" })).toBeNull();
    }
  },
);

test("feedback from the decided visit remains visible beside a Plan after a reload", async () => {
  ticket = {
    ...review,
    status: "In progress",
    place: {
      workflow: { id: "bugs", name: "Bug fixing" },
      ticket_type: null,
      step: {
        id: "fix",
        name: "Fixing",
        kind: "In progress",
        color: "teal",
        start: false,
        default: true,
      },
      last_decision: {
        id: "back",
        name: "Needs revisions",
        kind: "change_requested",
        activity_id: "review-feedback",
      },
    },
  };
  latest = update("A later unrelated note.");
  const invoke = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    if (
      command !== "get_activity" ||
      (args as { id: string }).id !== "review-feedback"
    )
      return invoke(command, args);
    return {
      id: "review-feedback",
      ticket_id: ticket.id,
      brief: "Please include the failing test.",
      reported_at: latest!.reported_at,
      updated_at: latest!.updated_at,
      editing_agent: null,
      supporting_document_id: null,
    };
  });
  render(ticketView(vi.fn(), [], undefined, null, undefined, true));
  const card = await screen.findByRole("region", { name: "Change requested" });
  expect(
    await within(card).findByText("Please include the failing test."),
  ).toBeTruthy();
  expect(within(card).queryByText("A later unrelated note.")).toBeNull();
});

test("a check of an older version offers Check again in place of the way on", async () => {
  ticket = {
    ...review,
    place: {
      workflow: { id: "flow", name: "Bug Fixing" },
      step: {
        id: "yours",
        name: "Your review",
        kind: "In review",
        color: "purple",
        default: false,
        start: false,
      },
      ticket_type: null,
      visit: { id: "visit-2", since: "2027-01-02T00:00:00Z", came_with: null },
      check: {
        step: "iris-check",
        outcome: "Passed",
        passed: true,
        agent: "Iris",
        revision: "a11ce00",
        outdated: true,
        newer_revision: "b21e6fa",
        newer_by: "Folio",
      },
    },
  };
  const answers = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(async (command: string, args?: object) =>
    command === "check_again"
      ? { kind: "runs", run: "run-9" }
      : answers(command, args),
  );
  open();
  const card = within(
    await screen.findByRole("region", { name: "Ready for review" }),
  );

  expect(
    card.getByRole("heading", { name: "Changed after this check" }),
  ).toBeTruthy();
  expect(
    await card.findByText("Folio changed the fix after this check: b21e6fa"),
  ).toBeTruthy();
  expect(card.queryByRole("button", { name: /Move to Done/ })).toBeNull();
  expect(card.getByRole("button", { name: /Ask for a change/ })).toBeTruthy();

  await userEvent.click(card.getByRole("button", { name: "Check again" }));
  await waitFor(() =>
    expect(bridge.invoke).toHaveBeenCalledWith("check_again", {
      requestId: expect.any(String),
      start: { reference: "T-KQ1", visit: "visit-2" },
    }),
  );
});
