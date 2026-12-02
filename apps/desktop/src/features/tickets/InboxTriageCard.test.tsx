// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, expect, test, vi } from "vitest";
import type { Ticket } from "@/lib/api/client";
import { TestReads } from "@/lib/workspace-reads/testing";
import { InboxTriageCard } from "./InboxTriageCard";
import {
  InboxTriageContext,
  type TriageSelection,
} from "./inbox-triage-context";
import { AgentContext } from "./ticket-agent-context";
import type { Entry } from "./inboxModel";
import { onTicketUpdate } from "./activity-composer-request";
import { ariaKeyShortcuts } from "@/lib/shortcuts";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
const opener = vi.hoisted(() => ({
  openUrl: vi.fn(async () => {}),
  revealItemInDir: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => bridge);
vi.mock("@tauri-apps/plugin-opener", () => opener);
window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

const ticket = (
  trashed: boolean,
  overrides: Partial<Ticket> = {},
): Ticket => ({
  id: "1",
  reference: "T-KQ1",
  title: "Protocol",
  status: "Todo",
  trashed,
  body: "",
  project_id: null,
  plan_id: null,
  availability: null,
  tags: [],
  parent: null,
  children: [],
  prerequisites: [],
  ...overrides,
});

const entry = (over: Partial<Entry>): Entry => ({
  id: 1,
  reference: "T-KQ1",
  title: "Protocol",
  kind: "reminder",
  from_value: "",
  to_value: "2020-01-01T00:00:00Z",
  timestamp: new Date().toISOString(),
  read: false,
  editing_agent: null,
  ...over,
});

function card(selected: Entry, record: Ticket): ReactNode {
  const selection: TriageSelection = { kind: "entry", entry: selected };
  return (
    <TestReads primed={{ ticket: record }}>
      <AgentContext
        value={{
          reference: record.reference,
          openedWithCard: false,
          ready: true,
          state: null,
          reportUnknownAnswer: () => {},
          update: null,
        }}
      >
        <InboxTriageContext
          value={{
            selection,
            line: { show: () => {}, dismiss: () => {} },
            chatId: null,
            openChat: () => {},
            position: null,
            setPosition: () => {},
            adjacent: () => {},
            registerWalk: () => {},
            choose: () => {},
          }}
        >
          <InboxTriageCard />
        </InboxTriageContext>
      </AgentContext>
    </TestReads>
  );
}

afterEach(() => {
  cleanup();
  bridge.invoke.mockReset();
  opener.openUrl.mockReset();
});

test("a due reminder on a Ticket in Trash can be cleared, but not replied to", async () => {
  bridge.invoke.mockImplementation(async (command: string) =>
    command === "reminder" ? "2020-01-01T00:00:00Z" : undefined,
  );
  render(card(entry({}), ticket(true)));
  const clear = await screen.findByRole("button", { name: /Clear reminder/ });
  expect((clear as HTMLButtonElement).disabled).toBe(false);
  expect(
    (screen.getByRole("button", { name: /Snooze/ }) as HTMLButtonElement)
      .disabled,
  ).toBe(false);
  expect(
    (screen.getByRole("button", { name: /Reply/ }) as HTMLButtonElement)
      .disabled,
  ).toBe(true);
  // The copy names what is blocked; Clear and Snooze still work.
  expect(
    screen.getByText("Restore the Ticket to reply or change it."),
  ).toBeTruthy();
  fireEvent.click(clear);
  await vi.waitFor(() =>
    expect(bridge.invoke).toHaveBeenCalledWith(
      "set_reminder",
      expect.objectContaining({ reference: "T-KQ1", dueAt: null }),
    ),
  );
});

test("the triage card reads an Activity's Markdown brief as plain text", async () => {
  render(
    card(
      entry({
        kind: "activity",
        to_value: "Needs review of the **conflict** section.",
        editing_agent: "claude-code",
      }),
      ticket(false),
    ),
  );
  expect(
    await screen.findByText("Needs review of the conflict section."),
  ).toBeTruthy();
});

test("an In review triage card uses Quiet Footer Flow with Mark read leading, Remind/Reply/Move to Done trailing, evidence links, and shortcuts", async () => {
  const reviewTicket = ticket(false, { status: "In review" });
  bridge.invoke.mockImplementation(async (command: string) => {
    if (command === "list_evidence")
      return [
        {
          id: "ev-1",
          kind: "pull_request",
          name: "PR #42",
          value: "https://github.com/acme/repo/pull/42",
          created_at: "2026-12-01T10:00:00Z",
          updated_at: "2026-12-01T10:00:00Z",
          editing_agent: "claude-code",
        },
        {
          id: "ev-2",
          kind: "verification",
          name: "Vitest",
          value: "42 passed",
          created_at: "2026-12-01T10:05:00Z",
          updated_at: "2026-12-01T10:05:00Z",
          editing_agent: "claude-code",
        },
      ];
    if (command === "show_ticket") return reviewTicket;
    if (command === "change_ticket")
      return { ...reviewTicket, status: "Done" };
    return undefined;
  });

  const replies: Array<string | undefined> = [];
  const offReply = onTicketUpdate("T-KQ1", (quote) => replies.push(quote));
  try {
    render(
      card(
        entry({
          kind: "status",
          from_value: "In progress",
          to_value: "In review",
          editing_agent: "claude-code",
        }),
        reviewTicket,
      ),
    );

    const region = screen.getByRole("region", { name: "Inbox triage" });
    const prButton = await within(region).findByRole("button", {
      name: "PR #42",
    });
    expect(within(region).getByText("Vitest: 42 passed")).toBeTruthy();
    fireEvent.click(prButton);
    await vi.waitFor(() =>
      expect(opener.openUrl).toHaveBeenCalledWith(
        "https://github.com/acme/repo/pull/42",
      ),
    );

    // Leading utility (Mark read) comes before trailing actions (Remind me, Reply, Move to Done),
    // and shortcut hints stay aria-hidden so button names stay clean.
    const markRead = within(region).getByRole("button", { name: "Mark read" });
    const remind = within(region).getByRole("button", { name: "Remind me" });
    const reply = within(region).getByRole("button", { name: "Reply" });
    const done = within(region).getByRole("button", { name: "Move to Done" });

    expect(markRead.getAttribute("aria-keyshortcuts")).toBe(
      ariaKeyShortcuts("inbox-read"),
    );
    expect(remind.getAttribute("aria-keyshortcuts")).toBe(
      ariaKeyShortcuts("inbox-remind"),
    );
    expect(reply.getAttribute("aria-keyshortcuts")).toBe(
      ariaKeyShortcuts("inbox-reply"),
    );
    expect(done.getAttribute("aria-keyshortcuts")).toBe(
      ariaKeyShortcuts("inbox-primary"),
    );

    const footer = region.querySelector('[data-slot="card-footer"]');
    expect(footer).not.toBeNull();
    expect(footer?.getAttribute("data-size")).toBe("wide");
    const footerButtons = within(footer as HTMLElement).getAllByRole("button");
    expect(footerButtons).toEqual([markRead, remind, reply, done]);

    // Existing keyboard shortcuts (R, H, Mod+Enter, E) continue to work.
    fireEvent.keyDown(document.body, { key: "r" });
    expect(replies).toHaveLength(1);

    fireEvent.keyDown(document.body, { key: "h" });
    expect(await screen.findByText("Snooze until")).toBeTruthy();
    fireEvent.keyDown(document.body, { key: "Escape" });

    fireEvent.keyDown(document.body, { key: "Enter", ctrlKey: true });
    await vi.waitFor(() =>
      expect(bridge.invoke).toHaveBeenCalledWith(
        "change_ticket",
        expect.objectContaining({
          reference: "T-KQ1",
          patch: { status: "Done" },
        }),
      ),
    );

    await vi.waitFor(() =>
      expect((markRead as HTMLButtonElement).disabled).toBe(false),
    );
    fireEvent.keyDown(document.body, { key: "e" });
    await vi.waitFor(() =>
      expect(bridge.invoke).toHaveBeenCalledWith(
        "set_inbox_read",
        expect.objectContaining({ ids: [1], read: true }),
      ),
    );
  } finally {
    offReply();
  }
});

test("an already-resolved review disables Move to Done while keeping Reply and Mark read available", async () => {
  bridge.invoke.mockResolvedValue([]);
  render(
    card(
      entry({
        kind: "status",
        from_value: "In progress",
        to_value: "In review",
      }),
      ticket(false, { status: "Done" }),
    ),
  );
  const done = await screen.findByRole("button", { name: "Move to Done" });
  expect((done as HTMLButtonElement).disabled).toBe(true);
  expect(
    (screen.getByRole("button", { name: "Reply" }) as HTMLButtonElement)
      .disabled,
  ).toBe(false);
  expect(
    (screen.getByRole("button", { name: "Mark read" }) as HTMLButtonElement)
      .disabled,
  ).toBe(false);
});
