// @vitest-environment jsdom
import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { useTicketRuns } from "@/features/automations/use-ticket-runs";
import type { TicketRun } from "@/features/automations/client";
import { useConflicts } from "@/features/sync-review/use-conflicts";
import { InboxAttentionProvider } from "@/features/tickets/inbox-attention";
import {
  useInboxAttention,
  useInboxBadge,
  useTicketReminders,
} from "@/features/tickets/use-inbox-attention";
import { usePullRequestAttention } from "@/features/tickets/use-pull-request-attention";
import { useSourceConnectionRefresh } from "@/features/tickets/useSourceConnectionRefresh";
import type { SourceStatus } from "@/lib/api/sources";
import type { ConflictSummary } from "@/lib/sync-review-api";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: bridge.invoke,
  Channel: class {
    onmessage: (payload: unknown) => void = () => {};
  },
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async () => () => {}),
}));

afterEach(() => {
  cleanup();
  bridge.invoke.mockReset();
  vi.restoreAllMocks();
});

test("inbox attention, badge, and reminders keep object identity when unchanged and update immediately on change", async () => {
  let reminders = [{ reference: "T-KQ1", due_at: "2020-01-01T00:00:00Z" }];
  let entries = [
    {
      id: 1,
      reference: "T-KQ1",
      title: "Reminder ticket",
      kind: "reminder",
      from_value: "",
      to_value: "2020-01-01T00:00:00Z",
      timestamp: "2020-01-01T00:00:00Z",
      read: false,
      editing_agent: null,
    },
  ];
  bridge.invoke.mockImplementation((command: string) => {
    if (command === "inbox_attention")
      return { entries, reviews: [], reminders };
    return [];
  });

  const signal = fakeChangeSignal();
  let badgeDraws = 0;
  let reminderDraws = 0;
  const seen: {
    attention: ReturnType<typeof useInboxAttention>;
    badge: ReturnType<typeof useInboxBadge>;
    reminders: ReturnType<typeof useTicketReminders>;
  } = { attention: null, badge: null, reminders: null };

  function BadgeConsumer() {
    badgeDraws += 1;
    seen.attention = useInboxAttention();
    seen.badge = useInboxBadge();
    return <output aria-label="needs">{seen.badge?.needsCount ?? -1}</output>;
  }
  function RemindersConsumer() {
    reminderDraws += 1;
    seen.reminders = useTicketReminders();
    return (
      <output aria-label="reminders">
        {seen.reminders?.get("T-KQ1") ?? "none"}
      </output>
    );
  }

  render(
    <TestReads signal={signal}>
      <InboxAttentionProvider>
        <BadgeConsumer />
        <RemindersConsumer />
      </InboxAttentionProvider>
    </TestReads>,
  );
  await act(async () => {});
  expect(screen.getByLabelText("needs").textContent).toBe("1");
  expect(screen.getByLabelText("reminders").textContent).toBe(
    "2020-01-01T00:00:00Z",
  );

  const attentionBefore = seen.attention;
  const badgeBefore = seen.badge;
  const remindersBefore = seen.reminders;
  badgeDraws = 0;
  reminderDraws = 0;

  // Unchanged outside update: references stay identical, consumers do not redraw.
  await act(async () => signal.change());
  expect(seen.attention).toBe(attentionBefore);
  expect(seen.badge).toBe(badgeBefore);
  expect(seen.reminders).toBe(remindersBefore);
  expect(badgeDraws).toBe(0);
  expect(reminderDraws).toBe(0);

  // Changed outside update: new reminder and entry arrive immediately.
  reminders = [
    ...reminders,
    { reference: "T-KQ2", due_at: "2020-01-02T00:00:00Z" },
  ];
  entries = [
    ...entries,
    {
      id: 2,
      reference: "T-KQ2",
      title: "Second reminder",
      kind: "reminder",
      from_value: "",
      to_value: "2020-01-02T00:00:00Z",
      timestamp: "2020-01-02T00:00:00Z",
      read: false,
      editing_agent: null,
    },
  ];
  await act(async () => signal.change());
  expect(screen.getByLabelText("needs").textContent).toBe("2");
  expect(seen.reminders?.get("T-KQ2")).toBe("2020-01-02T00:00:00Z");
  expect(seen.reminders).not.toBe(remindersBefore);
});

test("useConflicts keeps its array reference on an unchanged update and follows new or cleared conflicts", async () => {
  const conflict: ConflictSummary = {
    kind: "ticket",
    id: "guid-1",
    reference: "T-KQ1",
    title: "Conflict ticket",
    fields: ["status"],
    detected_at: "2026-11-11T18:41:00Z",
    read: false,
  };
  let current: ConflictSummary[] = [conflict];
  bridge.invoke.mockImplementation((command: string) =>
    command === "sync_conflicts" ? current.map((item) => ({ ...item })) : [],
  );

  const signal = fakeChangeSignal();
  let draws = 0;
  let latest: ConflictSummary[] = [];
  function View() {
    draws += 1;
    const { conflicts } = useConflicts();
    latest = conflicts;
    return <output>{conflicts.map((c) => c.reference).join(",")}</output>;
  }

  render(
    <TestReads signal={signal}>
      <View />
    </TestReads>,
  );
  await act(async () => {});
  expect(screen.getByRole("status").textContent).toBe("T-KQ1");
  const before = latest;
  draws = 0;

  // Unchanged outside update keeps array identity and draws 0 times.
  await act(async () => signal.change());
  expect(latest).toBe(before);
  expect(draws).toBe(0);

  // Adding a second conflict updates immediately.
  current = [
    conflict,
    { ...conflict, id: "guid-2", reference: "T-KQ2", title: "Second" },
  ];
  await act(async () => signal.change());
  expect(screen.getByRole("status").textContent).toBe("T-KQ1,T-KQ2");

  // Clearing conflicts updates immediately.
  current = [];
  await act(async () => signal.change());
  expect(screen.getByRole("status").textContent).toBe("");
});

test("usePullRequestAttention keeps its Map reference when unchanged and updates when flags change", async () => {
  const until = new Date(Date.now() + 60_000).toISOString();
  let rows: {
    reference: string;
    checks_failed_until: string[];
    changes_requested_until: string[];
  }[] = [
    {
      reference: "T-KQ1",
      checks_failed_until: [until],
      changes_requested_until: [],
    },
  ];
  bridge.invoke.mockImplementation((command: string) =>
    command === "ticket_pull_request_attention"
      ? rows.map((row) => ({
          ...row,
          checks_failed_until: [...row.checks_failed_until],
          changes_requested_until: [...row.changes_requested_until],
        }))
      : [],
  );

  const signal = fakeChangeSignal();
  const tickets = [
    { reference: "T-KQ1", trashed: false },
    { reference: "T-KQ2", trashed: false },
  ];
  let draws = 0;
  let latest: ReturnType<typeof usePullRequestAttention> | undefined;
  function View() {
    draws += 1;
    const attention = usePullRequestAttention(tickets);
    latest = attention;
    return (
      <output>
        {[...attention.entries()]
          .map(([ref, item]) => `${ref}:${item.kind}`)
          .join(",")}
      </output>
    );
  }

  render(
    <TestReads signal={signal}>
      <View />
    </TestReads>,
  );
  await act(async () => {});
  expect(screen.getByRole("status").textContent).toBe("T-KQ1:checks_failed");
  const before = latest;
  draws = 0;

  // Unchanged outside update keeps Map identity and draws 0 times.
  await act(async () => signal.change());
  expect(latest).toBe(before);
  expect(draws).toBe(0);

  // Changed pull request flag updates immediately.
  rows = [
    {
      reference: "T-KQ2",
      checks_failed_until: [],
      changes_requested_until: [until],
    },
  ];
  await act(async () => signal.change());
  expect(screen.getByRole("status").textContent).toBe(
    "T-KQ2:changes_requested",
  );
  expect(latest).not.toBe(before);
});

test("useTicketRuns keeps equal runs unchanged, ignores changes while inactive, and updates when runs change", async () => {
  const run = (id: string, status: TicketRun["status"]): TicketRun => ({
    id,
    automation_id: "auto-1",
    automation_name: "Triage",
    status,
    reason: null,
    needs_you: false,
    answer: null,
    automation_deleted: false,
    ticket: { id: "t-1", reference: "T-KQ1", title: "Ticket" },
    created_at: "2026-11-11T18:41:00Z",
  });
  let current: TicketRun[] = [run("r-1", "completed")];
  bridge.invoke.mockImplementation((command: string) =>
    command === "automation_run_list_for_ticket"
      ? current.map((item) => ({ ...item, ticket: { ...item.ticket } }))
      : [],
  );

  const signal = fakeChangeSignal();
  let latest: TicketRun[] = [];
  let inactiveDraws = 0;
  function ActiveView() {
    const { runs } = useTicketRuns("T-KQ1", true);
    latest = runs;
    return (
      <output aria-label="active">{runs.map((r) => r.id).join(",")}</output>
    );
  }
  function InactiveView() {
    inactiveDraws += 1;
    useTicketRuns("T-KQ1", false);
    return null;
  }

  render(
    <TestReads signal={signal}>
      <ActiveView />
      <InactiveView />
    </TestReads>,
  );
  await act(async () => {});
  expect(screen.getByLabelText("active").textContent).toBe("r-1");
  const before = latest;
  inactiveDraws = 0;

  // Equal answer keeps the exact array identity; inactive view draws 0 times.
  await act(async () => signal.change());
  expect(latest).toBe(before);
  expect(inactiveDraws).toBe(0);

  // Changed answer updates immediately.
  current = [run("r-2", "needs_attention"), run("r-1", "completed")];
  await act(async () => signal.change());
  expect(screen.getByLabelText("active").textContent).toBe("r-2,r-1");
  expect(latest).not.toBe(before);
});

test("useSourceConnectionRefresh preserves its return object and outcomes across unrelated renders", () => {
  const health: SourceStatus[] = [];
  const readHealth = vi.fn();
  const seen: ReturnType<typeof useSourceConnectionRefresh>[] = [];
  function View({ tick }: { tick: number }) {
    seen.push(useSourceConnectionRefresh(health, readHealth, false));
    return <output>{tick}</output>;
  }
  const { rerender } = render(<View tick={0} />);
  rerender(<View tick={1} />);
  expect(seen).toHaveLength(2);
  expect(seen[1]).toBe(seen[0]);
  expect(seen[1]?.outcomes).toBe(seen[0]?.outcomes);
  expect(seen[1]?.start).toBe(seen[0]?.start);
  expect(seen[1]?.cancel).toBe(seen[0]?.cancel);
});
