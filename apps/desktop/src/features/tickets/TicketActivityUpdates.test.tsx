// @vitest-environment jsdom
import { StrictMode, useState } from "react";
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
import type { ActivityFeedEntry, Ticket } from "@/lib/api/client";
import { TestReads } from "@/lib/workspace-reads/testing";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import type { ChangeSignal } from "@/lib/workspace-reads";
import { bridgeDefault, unknownCommands } from "@/test/bridge-defaults";
import { TicketDetails } from "./TicketDetails";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);

const ticket: Ticket = {
  id: "ship-rail",
  reference: "T-KQ1",
  title: "Ship the rail",
  body: "The updated reading layout.",
  status: "In progress",
  project_id: null,
  plan_id: null,
  availability: null,
  tags: [],
  trashed: false,
  parent: null,
  children: [],
  prerequisites: [],
};
const other = {
  ...ticket,
  id: "other-ticket",
  reference: "T-KQ2",
  title: "Another ticket",
  status: "Todo",
};
const at = (day: number) => `2026-11-${day}T11:00:00.000Z`;

function update(id: string, brief: string, day: number, author: string | null) {
  return {
    type: "authored" as const,
    activity: {
      id,
      brief,
      ticket_id: ticket.id,
      reported_at: at(day),
      updated_at: at(day),
      editing_agent: author,
      supporting_document_id: null,
    },
  };
}

let record: Ticket;
let updates: ReturnType<typeof update>[];
let automatic: Extract<ActivityFeedEntry, { type: "automatic" }>[];
let workspace: string;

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
  workspace = "my-workspace";
  record = ticket;
  updates = [update("old", "Previous report", 21, "codex")];
  automatic = [];
  bridge.invoke.mockImplementation(
    async (
      command: string,
      args?: {
        reference?: string;
        updatesOnly?: boolean;
        offset?: number;
        id?: string;
      },
    ) => {
      const selected = args?.reference === ticket.reference;
      if (command === "show_ticket") return selected ? record : other;
      if (command === "attachment_workspace_id") return workspace;
      if (command === "activity_feed") {
        if (!selected) return [];
        const offset = args?.offset ?? 0;
        return (args?.updatesOnly ? updates : [...automatic, ...updates]).slice(
          offset,
          offset + 50,
        );
      }
      if (command === "get_activity")
        return selected
          ? (updates.find(({ activity }) => activity.id === args?.id)
              ?.activity ?? null)
          : null;
      if (command === "latest_update") {
        const latest = selected ? updates[0]?.activity : undefined;
        return latest
          ? {
              ...latest,
              activity_id: latest.id,
              brief: { text: latest.brief, truncated: false },
            }
          : null;
      }
      return bridgeDefault(command, args);
    },
  );
});

afterEach(async () => {
  cleanup();
  await Promise.resolve();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  bridge.invoke.mockReset();
  expect(unknownCommands.splice(0)).toEqual([]);
  localStorage.clear();
});

function Detail({
  signal,
  inboxTarget,
}: {
  signal?: ChangeSignal;
  inboxTarget?: { reference: string; id: string; key: number };
} = {}) {
  const [selected, setSelected] = useState<string | null>(ticket.reference);
  return (
    <TestReads {...(signal && { signal })}>
      <button type="button" onClick={() => setSelected(ticket.reference)}>
        Open first ticket
      </button>
      <TicketDetails
        selected={selected}
        opened={[ticket.reference, other.reference]}
        onAdjacent={() =>
          setSelected(
            selected === ticket.reference ? other.reference : ticket.reference,
          )
        }
        position={{ index: selected === ticket.reference ? 1 : 2, total: 2 }}
        mention={null}
        {...(inboxTarget && { inboxTarget })}
        expanded={false}
        onExpand={() => {}}
        onReturn={() => {}}
        setSelected={setSelected}
        projects={[]}
        plans={[]}
        onMentionReady={() => {}}
        onClearMention={() => {}}
      />
    </TestReads>
  );
}

function addNewUpdates() {
  updates = [
    update("latest", "Most recent report", 25, "codex"),
    update("mine", "My update", 24, null),
    update("another-report", "Another new report", 23, "claude"),
    ...updates,
  ];
}

const card = () =>
  within(screen.getByRole("region", { name: "Latest update" }));
const activity = () => within(screen.getByRole("region", { name: "Activity" }));
const stub = /Latest update.*shown above/;

test("All keeps the link to the latest report between newer and older events", async () => {
  updates = [update("latest", "Most recent report", 25, "codex"), ...updates];
  automatic = [26, 24].map((day) => ({
    type: "automatic",
    id: day,
    event: {
      kind: "evidence",
      from_value: "",
      to_value: `Verification ${day}`,
      timestamp: at(day),
      editing_agent: "reviewer",
    },
  }));
  render(<Detail />);
  const section = within(
    await screen.findByRole("region", { name: "Activity" }),
  );
  const timeline = await section.findByRole("list", {
    name: "Activity timeline",
  });
  fireEvent.click(section.getByRole("radio", { name: "All" }));
  await waitFor(() =>
    expect(timeline.querySelectorAll('[data-slot="event-group"]')).toHaveLength(
      2,
    ),
  );
  const rows = [...timeline.children];
  const row = within(timeline)
    .getByRole("button", { name: stub })
    .closest("li");
  expect(rows.indexOf(row!)).toBe(1);
  expect(screen.getAllByText("Most recent report")).toHaveLength(1);
});

test("uses a spine-aligned node only while the card shows the update and jumps back to the decision card", async () => {
  render(<Detail />);
  const decisionCard = await screen.findByRole("region", {
    name: "Latest update",
  });
  expect(await card().findByText("Previous report")).toBeTruthy();
  const stubButton = (await activity().findByText(stub)).closest("button")!;
  expect(
    stubButton.closest('[data-slot="timeline"]')?.getAttribute("data-variant"),
  ).toBe("spine");
  expect(stubButton.closest('[data-slot="spine-row"]')).not.toBeNull();
  fireEvent.click(stubButton);
  expect(document.activeElement).toBe(decisionCard);
  expect(activity().queryByText("Previous report")).toBeNull();
  expect(screen.queryByRole("img", { name: "New" })).toBeNull();

  cleanup();
  record = { ...ticket, trashed: true };
  render(<Detail />);
  await screen.findByRole("region", { name: "Activity" });
  expect(await activity().findByText("Previous report")).toBeTruthy();
  expect(activity().queryByText(stub)).toBeNull();
});

test.each(["Todo", "Done"])(
  "leads with the latest report and keeps older updates in Activity when the ticket is %s",
  async (status) => {
    record = { ...ticket, status };
    addNewUpdates();
    render(<Detail />);

    const report = await screen.findByRole("region", { name: "Latest update" });
    expect(within(report).getByText("Most recent report")).toBeTruthy();
    expect(within(report).getByText("codex")).toBeTruthy();
    expect(within(report).getByRole("button", { name: "Reply" })).toBeTruthy();
    expect(await activity().findByRole("button", { name: stub })).toBeTruthy();
    expect(await activity().findByText("My update")).toBeTruthy();
    expect(screen.getAllByText("Most recent report")).toHaveLength(1);
  },
);

test.each([0, 40])(
  "reveals a clipped update link on tab with a scroll offset of %i",
  async (scrollTop) => {
    record = { ...ticket, status: "Todo" };
    updates = [
      update("latest", "Newest report", 22, "codex"),
      update(
        "long",
        [
          "[First link](https://example.test/first)",
          "",
          "Additional update text.",
          "",
          "| Evidence |",
          "| --- |",
          "| [Clipped link](https://example.test/last) |",
        ].join("\n"),
        21,
        "codex",
      ),
    ];
    vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockImplementation(
      function (this: HTMLElement) {
        return this.classList.contains("ui-clamp-body") ? 100 : 0;
      },
    );
    const computedStyle = window.getComputedStyle;
    vi.spyOn(window, "getComputedStyle").mockImplementation(
      (element, pseudo) => {
        const style = computedStyle(element, pseudo);
        if (element.classList.contains("ui-clamp-body"))
          style.lineHeight = "20px";
        if (element.classList.contains("markdown-table-scroll"))
          style.overflowY = "auto";
        return style;
      },
    );
    const user = userEvent.setup();
    render(<Detail />);

    const panel = within(
      await screen.findByRole("region", { name: "Activity" }),
    );
    const more = await panel.findByRole("button", {
      name: "Show full update",
      expanded: false,
    });
    const brief = document.getElementById(more.getAttribute("aria-controls")!)!;
    const firstLink = within(brief).getByRole("link", { name: "First link" });
    const clippedLink = within(brief).getByRole("link", {
      name: "Clipped link",
    });
    const table = clippedLink.closest<HTMLElement>(".markdown-table-scroll")!;
    const scroller = brief.closest<HTMLElement>(".detail-scroll")!;
    vi.spyOn(scroller, "clientHeight", "get").mockReturnValue(100);
    vi.spyOn(scroller, "getBoundingClientRect").mockReturnValue(
      new DOMRect(0, 80, 240, 100),
    );
    vi.spyOn(brief, "getBoundingClientRect").mockReturnValue(
      new DOMRect(0, 100, 240, 80),
    );
    vi.spyOn(firstLink, "getBoundingClientRect").mockReturnValue(
      new DOMRect(0, 100, 60, 20),
    );
    vi.spyOn(clippedLink, "getBoundingClientRect").mockImplementation(
      () =>
        new DOMRect(
          0,
          180 - (brief.hasAttribute("data-clamped") ? brief.scrollTop : 0),
          60,
          20,
        ),
    );

    act(() => firstLink.focus());
    expect(more.getAttribute("aria-expanded")).toBe("false");
    expect(scroller.scrollTop).toBe(0);

    act(() => more.focus());
    brief.scrollTop = scrollTop;
    await user.tab({ shift: true });
    expect(document.activeElement).toBe(clippedLink);
    expect(
      panel.getByRole("button", { name: "Show less", expanded: true }),
    ).toBe(more);
    expect(table.scrollTop).toBe(0);
    expect(scroller.scrollTop).toBe(60);
  },
);

function fillFirstPageWithChanges() {
  automatic = Array.from({ length: 50 }, (_, id) => ({
    type: "automatic",
    id,
    event: {
      kind: "status",
      from_value: "Todo",
      to_value: "In progress",
      timestamp: at(26),
      editing_agent: null,
    },
  }));
  localStorage.setItem("ticketd:activity-view", "all");
}

test("the latest update stub can edit an update outside the loaded All page", async () => {
  fillFirstPageWithChanges();
  render(<Detail />);

  await screen.findByRole("region", { name: "Activity" });
  expect(await activity().findByText(stub)).toBeTruthy();
  const actions = await activity().findByRole("button", {
    name: /Actions for update from/,
  });
  fireEvent.pointerDown(actions, { button: 0, ctrlKey: false });
  expect(await screen.findByRole("menuitem", { name: "Reply" })).toBeTruthy();
  expect(screen.getByRole("menuitem", { name: "Delete update…" })).toBeTruthy();
  fireEvent.click(screen.getByRole("menuitem", { name: "Edit update" }));
  const editor = await activity().findByRole("form", { name: "Edit update" });
  expect(
    (
      await within(editor).findByRole("textbox", {
        name: "Edit update rich text",
      })
    ).textContent,
  ).toContain("Previous report");
});

test("an older update reached by a direct link in All is not marked Latest", async () => {
  fillFirstPageWithChanges();
  addNewUpdates();
  render(
    <Detail inboxTarget={{ reference: ticket.reference, id: "old", key: 1 }} />,
  );

  expect(await screen.findByText("Most recent report")).toBeTruthy();
  expect(await activity().findByText(stub)).toBeTruthy();
  const linked = await activity().findByLabelText("Selected update");
  expect(within(linked).getByText("Previous report")).toBeTruthy();
  expect(within(linked).queryByText("Latest")).toBeNull();
});

test.each(["close", "switch", "quit"] as const)(
  "catches up since last leaving by %s",
  async (way) => {
    vi.spyOn(Date, "now").mockReturnValue(Date.parse(at(22)));
    const signal = fakeChangeSignal();
    const first = render(
      <StrictMode>
        <Detail signal={signal} />
      </StrictMode>,
    );
    await screen.findByRole("region", { name: "Latest update" });
    await card().findByText("Previous report");
    expect(screen.queryByRole("img", { name: "New" })).toBeNull();

    if (way === "close") {
      fireEvent.click(
        screen.getByRole("button", { name: "Close ticket details" }),
      );
    } else if (way === "switch") {
      fireEvent.click(screen.getByRole("button", { name: "Next ticket" }));
      await screen.findByRole("heading", { name: "Another ticket" });
    } else {
      window.dispatchEvent(new Event("ticketd:window-quitting"));
    }
    await act(async () => {});
    vi.mocked(Date.now).mockReturnValue(Date.parse(at(26)));
    addNewUpdates();
    await act(async () => signal.change());
    if (way === "close") {
      fireEvent.click(
        screen.getByRole("button", { name: "Open first ticket" }),
      );
    } else if (way === "switch") {
      fireEvent.click(screen.getByRole("button", { name: "Previous ticket" }));
    } else {
      first.unmount();
      render(<Detail />);
    }
    await screen.findByRole("region", { name: "Latest update" });
    await card().findByText("Most recent report");
    expect(await card().findByRole("img", { name: "New" })).toBeTruthy();
    const divider = await activity().findByText("New since you last looked");
    expect(divider).toBeTruthy();
    expect(
      divider
        .closest(".activity-new-divider")
        ?.classList.contains("activity-muted"),
    ).toBe(false);
    const anotherReport = activity().getByRole("article", {
      name: "Update by claude",
    });
    expect(
      within(anotherReport).getByRole("img", { name: "New" }),
    ).toBeTruthy();
    const mine = activity().getByRole("article", { name: "Update by you" });
    expect(within(mine).queryByRole("img", { name: "New" })).toBeNull();
    const earlierReport = activity().getByRole("article", {
      name: "Update by codex",
    });
    expect(
      within(earlierReport).queryByRole("img", { name: "New" }),
    ).toBeNull();
  },
);

test("an earlier visit applies only inside the same Workspace", async () => {
  vi.spyOn(Date, "now").mockReturnValue(Date.parse(at(22)));
  render(<Detail />);
  await screen.findByRole("region", { name: "Latest update" });
  await card().findByText("Previous report");
  fireEvent.click(screen.getByRole("button", { name: "Close ticket details" }));
  await act(async () => {});
  cleanup();

  workspace = "another-workspace";
  vi.mocked(Date.now).mockReturnValue(Date.parse(at(26)));
  addNewUpdates();
  render(<Detail />);
  await screen.findByRole("region", { name: "Latest update" });
  await card().findByText("Most recent report");
  expect(screen.queryByRole("img", { name: "New" })).toBeNull();
  cleanup();

  workspace = "my-workspace";
  render(<Detail />);
  await screen.findByRole("region", { name: "Latest update" });
  expect(await card().findByRole("img", { name: "New" })).toBeTruthy();
});
