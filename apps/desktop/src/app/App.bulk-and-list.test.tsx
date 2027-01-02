// @vitest-environment jsdom
import { vi } from "vitest";

vi.mock(
  "@/lib/feature-availability",
  async () => (await import("./app-test-mocks")).graphAvailability,
);
vi.mock(
  "@tauri-apps/api/core",
  async () => (await import("./app-test-mocks")).tauriCoreMock,
);
vi.mock("@/lib/sync-api", async (original) => ({
  ...(await original<typeof import("@/lib/sync-api")>()),
  onSyncStatus: (await import("./app-test-mocks")).onSyncStatusMock,
}));
vi.mock("@/features/tickets/DependencyGraph", () => ({ default: () => null }));
vi.mock(
  "@/components/layout/launch",
  async () => (await import("./app-test-mocks")).launchMock,
);
vi.mock(
  "@uiw/react-codemirror",
  async () => (await import("./app-test-mocks")).codeMirrorMock,
);

import { githubWireSource } from "@/test/source-fixtures";
import { DraftRecoveryProvider } from "@/lib/draft-recovery";
import type { SourceHealth } from "@/lib/api/sources";
import { chooseFilter } from "@/test/filters";
import { deferred } from "@/lib/workspace-reads/test-support";
import { setPreference } from "@/lib/preferences";
import {
  act,
  cleanup,
  fireEvent,
  render,
  waitFor,
  screen,
  within,
} from "@testing-library/react";
import { expect, test } from "vitest";
import { App } from "@/app/App";
import { launch } from "@/components/layout/launch";
import { bridgeDefault } from "@/test/bridge-defaults";
import { syncStatus, syncSettings } from "@/features/sync/sync-fixtures";
import {
  altBack,
  bridge,
  bulkTicket,
  counted,
  setupWorkspaceGraph,
  openMenu,
  renderBulk,
  setupAppTestLifecycle,
  viewportState,
} from "./app-test-harness";

setupAppTestLifecycle();

async function openManageMenu(label: string, item: string) {
  fireEvent.keyDown(screen.getByRole("button", { name: label }), {
    key: "Enter",
  });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(screen.getByRole("menuitem", { name: item }));
}

/** Collapse the sidebar and let the groups finish folding into their icons. */
async function foldSidebar() {
  fireEvent.click(screen.getByRole("button", { name: "Collapse sidebar" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(500);
  });
}

// Like renderBulk, but a command with no handler gets the shared default.
async function renderReplaceable(handlers: Record<string, unknown>) {
  vi.useFakeTimers();
  bridge.invoke.mockImplementation(async (command: string, args?: never) => {
    if (!(command in handlers)) return bridgeDefault(command, args);
    const handler = handlers[command];
    return typeof handler === "function" ? handler(args) : handler;
  });
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
}

const driveOptions = {
  local: { tickets: 2, documents: 0, attachments: 0 },
  existing: [
    {
      folder_id: "folder-1",
      folder_name: "ticketd · other",
      last_synced_by: "Studio",
      last_synced_at: "2026-11-01T00:00:00Z",
      counts: { tickets: 2, documents: 0, attachments: 0 },
    },
  ],
  reconnect: null,
};

/** T-KQ1 to T-KQ51, all Todo unless `overrides` says otherwise for an index. */
const matchingTickets = (overrides: (index: number) => object = () => ({})) =>
  Array.from({ length: 51 }, (_, index) => ({
    ...bulkTicket(1, overrides(index)),
    id: String(index + 1),
    reference: `T-KQ${index + 1}`,
  }));

/**
 * Lists the first 50 of `all` (51 tickets) and selects every one through
 * "Select all 51 matching". A read by reference answers from `all` as it is.
 */
async function selectAllMatching(
  all: ReturnType<typeof matchingTickets>,
  handlers: Record<string, unknown> = {},
) {
  await renderBulk({
    find_tickets: (args: {
      filter: { offset: number };
      references?: string[];
    }) =>
      args.references
        ? all
        : all.slice(args.filter.offset, args.filter.offset + 50),
    count_tickets: () => counted({ todo: 51 }),
    ...handlers,
  });
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  openMenu("More selected ticket actions");
  fireEvent.click(screen.getByRole("menuitem", { name: "Select all 50" }));
  openMenu("More selected ticket actions");
  fireEvent.click(
    screen.getByRole("menuitem", { name: "Select all 51 matching" }),
  );
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
}

test("a failed refresh keeps saved tickets and shows its actionable cause until recovery", async () => {
  let missing = false;
  const cause =
    "cannot reopen workspace at /data/ticketd/workspace.sqlite3: unable to open database file. Restore the workspace file or make its folder available, then retry";
  await renderBulk({
    find_tickets: () => {
      if (missing) throw new Error(cause);
      return [bulkTicket(1)];
    },
  });
  const row = screen.getByRole("button", { name: /First/ });
  missing = true;
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.getByText(/Can’t refresh/)).toBeTruthy();
  expect(screen.getByRole("button", { name: /First/ })).toBe(row);

  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  // The line keeps its place; the cause waits under Details.
  expect(screen.getByText(/Can’t refresh/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Details" }));
  expect(screen.getByText(cause)).toBeTruthy();
  expect(screen.getByRole("button", { name: /First/ })).toBe(row);

  missing = false;
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.queryByText(/Can’t refresh/)).toBeNull();
  expect(screen.getByRole("button", { name: /First/ })).toBe(row);
});

test("shows the bulk bar only while tickets are selected and applies one status change", async () => {
  let tickets = [bulkTicket(1), bulkTicket(2)];
  await renderBulk({
    find_tickets: () => tickets,
    show_ticket: () => tickets[0],
    bulk_status: (args: { references: string[]; status: string }) => {
      tickets = tickets.map((ticket) =>
        args.references.includes(ticket.reference)
          ? { ...ticket, status: args.status }
          : ticket,
      );
      return tickets;
    },
  });
  expect(screen.queryByRole("region", { name: "Bulk edit" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: /First/ }));
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  expect(screen.getByText("1 selected")).toBeTruthy();
  openMenu("More selected ticket actions");
  fireEvent.click(screen.getByRole("menuitem", { name: "Select all 2" }));
  expect(screen.getByText("2 selected")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Select all 2" })).toBeNull();
  openMenu("Status of selected tickets");
  fireEvent.click(screen.getByRole("menuitem", { name: "Done" }));
  await act(async () => {});
  expect(
    screen.getByRole("button", { name: /First/ }).getAttribute("aria-pressed"),
  ).toBe("true");
  expect(screen.getByRole("heading", { name: "Done" })).toBeTruthy();
  expect(screen.queryByText("2 selected")).toBeNull();
  // The outcome is the pane's status line, where the bar was (P6).
  expect(
    screen
      .getAllByRole("status")
      .some((line) => line.textContent?.includes("Set 2 tickets to Done")),
  ).toBe(true);
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  fireEvent.click(screen.getByRole("button", { name: "Clear selection" }));
  expect(screen.queryByRole("button", { name: "Clear selection" })).toBeNull();
});

test("keeps the selection and retries a failed bulk change with the same request ID", async () => {
  const requests: string[] = [];
  let fail = true;
  await renderBulk({
    find_tickets: () => [bulkTicket(1), bulkTicket(2)],
    bulk_status: (args: { requestId: string }) => {
      requests.push(args.requestId);
      if (fail) throw { code: "unavailable", message: "RAW-DIAGNOSTIC-0xdead" };
      return [];
    },
  });
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ2" }));
  openMenu("Status of selected tickets");
  fireEvent.click(screen.getByRole("menuitem", { name: "Done" }));
  await act(async () => {});
  const alert = screen.getByRole("alert").textContent;
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Retry" }),
  );
  expect(alert).toContain("The selection is kept");
  expect(alert).not.toContain("RAW-DIAGNOSTIC-0xdead");
  fireEvent.click(screen.getByRole("button", { name: "Details" }));
  expect(screen.getByText("RAW-DIAGNOSTIC-0xdead")).toBeTruthy();
  fireEvent.keyDown(document.activeElement!, { key: "Escape" });
  expect(screen.getByText("2 selected")).toBeTruthy();
  fail = false;
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await act(async () => {});
  expect(requests).toHaveLength(2);
  expect(requests[1]).toBe(requests[0]);
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.queryByText("2 selected")).toBeNull();
  // The menu that started the change is gone; focus goes back to the list.
  expect(document.activeElement?.classList.contains("ticket-row")).toBe(true);
});

test("names the ticket the core rejected and offers no Retry that cannot succeed", async () => {
  await renderBulk({
    find_tickets: () => [bulkTicket(1), bulkTicket(2)],
    bulk_status: () => {
      throw {
        code: "batch_operation",
        index: 1,
        message: "invalid batch: T-KQ2 is trashed",
      };
    },
  });
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ2" }));
  openMenu("Status of selected tickets");
  fireEvent.click(screen.getByRole("menuitem", { name: "Done" }));
  await act(async () => {});
  const alert = screen.getByRole("alert");
  expect(
    within(screen.getByRole("region", { name: "Bulk edit" })).getByRole(
      "alert",
    ),
  ).toBe(alert);
  expect(alert.contains(document.activeElement)).toBe(true);
  expect(alert.textContent).toContain("T-KQ2");
  expect(alert.textContent).not.toContain("is trashed");
  fireEvent.click(screen.getByRole("button", { name: "Details" }));
  expect(screen.getByText("invalid batch: T-KQ2 is trashed")).toBeTruthy();
  fireEvent.keyDown(document.activeElement!, { key: "Escape" });
  expect(alert.textContent).toContain("Nothing changed.");
  expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
  expect(screen.getByText("2 selected")).toBeTruthy();
});

test("moves selected tickets to a project from the direct Project control", async () => {
  const changes: unknown[] = [];
  await renderBulk({
    find_tickets: () => [bulkTicket(1)],
    list_projects: () => [
      { id: "p1", name: "Project one", path: "/p", paths: ["/p"] },
    ],
    change_tickets: (args: { request: { tickets: string[]; to: unknown } }) => {
      expect(args.request.tickets).toEqual(["T-KQ1"]);
      changes.push(args.request.to);
      return { kind: "applied", change: "moved", tickets: [] };
    },
  });
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  openMenu("Project of selected tickets");
  fireEvent.click(screen.getByRole("menuitem", { name: "Project one" }));
  await act(async () => {});
  expect(changes).toEqual([{ kind: "project", id: "p1" }]);
});

test("a bulk change reloads the list once: its write report already moves the shared version", async () => {
  let lists = 0;
  await renderBulk({
    // The selection's own read names its tickets; only list reads count here.
    find_tickets: (args?: { references?: string[] }) => {
      if (!args?.references) lists += 1;
      return [bulkTicket(1)];
    },
    list_projects: () => [
      { id: "p1", name: "Project one", path: "/p", paths: ["/p"] },
    ],
    change_tickets: () => ({ kind: "applied", change: "moved", tickets: [] }),
  });
  const before = lists;
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  openMenu("Project of selected tickets");
  fireEvent.click(screen.getByRole("menuitem", { name: "Project one" }));
  for (let turn = 0; turn < 5; turn += 1)
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
  expect(lists - before).toBe(1);
});

/** A List read that answers only when the test releases it. */
function heldListReads() {
  let release: ((tickets: unknown[]) => void) | null = null;
  let held = false;
  let lists = 0;
  return {
    get lists() {
      return lists;
    },
    hold: () => {
      held = true;
    },
    get isHeld() {
      return held;
    },
    answer(current: () => unknown[]) {
      return (args?: { references?: string[] }) => {
        if (args?.references) return current();
        lists += 1;
        if (!held) return current();
        return new Promise<unknown[]>((resolve) => {
          release = () => resolve(current());
        });
      };
    },
    release: async () => {
      held = false;
      release?.(null as never);
      await settleTurns();
    },
  };
}

/** The mock bridge's change token moves on every read; this one stands still. */
function unchangedWorkspace() {
  const spy = vi.spyOn(bridge.token, "next").mockReturnValue(7);
  return () => spy.mockRestore();
}

async function settleTurns() {
  for (let turn = 0; turn < 5; turn += 1)
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
}

/** The core's batch: stores the change and returns only the batch's rows. */
function commit(
  stored: { reference: string }[],
  references: string[],
  to: object,
) {
  const batch: unknown[] = [];
  stored.forEach((ticket, index) => {
    if (!references.includes(ticket.reference)) return;
    stored[index] = { ...ticket, ...to } as never;
    batch.push(stored[index]);
  });
  return batch;
}

const rowStatus = (name: RegExp) =>
  screen.getByRole("button", { name }).getAttribute("data-status");

test("a bulk status change shows every returned row before the List read answers, with one refresh", async () => {
  const restoreToken = unchangedWorkspace();
  const stored = [bulkTicket(1), bulkTicket(2), bulkTicket(3)];
  const reads = heldListReads();
  await renderBulk({
    find_tickets: reads.answer(() => stored),
    bulk_status: (args: { references: string[]; status: string }) => {
      reads.hold();
      return commit(stored, args.references, { status: args.status });
    },
  });
  const before = reads.lists;
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ2" }));
  openMenu("Status of selected tickets");
  fireEvent.click(screen.getByRole("menuitem", { name: "Done" }));
  await settleTurns();
  // The refresh is still held, yet both confirmed rows already agree.
  expect(reads.lists - before).toBe(1);
  expect(rowStatus(/First/)).toBe("Done");
  expect(rowStatus(/Second/)).toBe("Done");
  expect(rowStatus(/Third/)).toBe("Todo");
  await reads.release();
  expect(rowStatus(/First/)).toBe("Done");
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  expect(reads.lists - before).toBe(1);
  restoreToken();
});

test.each([
  ["the rows", false],
  ["the matching Open Ticket", true],
])(
  "a bulk tag change shows %s before the List read answers",
  async (_, opened) => {
    const restoreToken = unchangedWorkspace();
    const stored = [bulkTicket(1), bulkTicket(2), bulkTicket(3)];
    const reads = heldListReads();
    await renderBulk({
      find_tickets: reads.answer(() => stored),
      // A re-read of the Open Ticket is held too, so only the report can show the tag.
      show_ticket: (args: { reference: string }) =>
        reads.isHeld
          ? new Promise(() => {})
          : stored.find((ticket) => ticket.reference === args.reference),
      search_tags: ["bug"],
      ticket_tag_vocabulary: {
        groups: [{ id: "type", name: "Type" }],
        tags: [{ id: "bug", name: "bug", group_id: "type" }],
        read_only: false,
      },
      bulk_change: (args: { references: string[]; change: unknown }) => {
        reads.hold();
        return commit(stored, args.references, { tags: ["bug"] });
      },
    });
    const before = reads.lists;
    if (opened) {
      fireEvent.click(screen.getByRole("button", { name: /First/ }));
      await settleTurns();
    }
    fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
    fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ2" }));
    openMenu("Tags of selected tickets");
    fireEvent.click(screen.getByRole("menuitem", { name: "Add tag…" }));
    await settleTurns();
    const dialog = screen.getByRole("dialog", { name: "Add tag" });
    fireEvent.click(within(dialog).getByRole("option", { name: "bug" }));
    fireEvent.click(within(dialog).getByRole("button", { name: "Add tag" }));
    await settleTurns();
    expect(reads.lists - before).toBe(1);
    const rowText = (name: RegExp) =>
      screen.getByRole("button", { name }).closest("li")?.textContent;
    if (opened) {
      // The Open Ticket itself shows the tag, not just the navigator beside it.
      const detail = document.querySelector<HTMLElement>(
        "section.ticket-detail",
      );
      expect(within(detail as HTMLElement).getByText("bug")).toBeTruthy();
      expect(rowText(/Second/)).toContain("bug");
    } else {
      expect(rowText(/First/)).toContain("bug");
      expect(rowText(/Second/)).toContain("bug");
    }
    // The unselected row is left alone either way.
    expect(rowText(/Third/)).not.toContain("bug");
    await reads.release();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2000);
    });
    expect(reads.lists - before).toBe(1);
    restoreToken();
  },
);

test("a failed refresh after a bulk edit keeps the confirmed rows and offers Retry", async () => {
  const stored = [bulkTicket(1), bulkTicket(2)];
  let failing = false;
  await renderBulk({
    find_tickets: (args?: { references?: string[] }) => {
      if (!args?.references && failing) throw new Error("offline");
      return stored;
    },
    bulk_status: (args: { references: string[]; status: string }) => {
      failing = true;
      return commit(stored, args.references, { status: args.status });
    },
  });
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  openMenu("Status of selected tickets");
  fireEvent.click(screen.getByRole("menuitem", { name: "Done" }));
  await settleTurns();
  expect(rowStatus(/First/)).toBe("Done");
  expect(rowStatus(/Second/)).toBe("Todo");
  // Retry belongs to the List's refresh failure, not to any other button.
  const failure = screen.getByText(/Can’t refresh/).closest("[role=status]");
  expect(
    within(failure as HTMLElement).getByRole("button", { name: "Retry" }),
  ).toBeTruthy();
});

test("a bulk status change leaves an unrelated Open Ticket's draft and row alone", async () => {
  const restoreToken = unchangedWorkspace();
  const stored = [bulkTicket(1), bulkTicket(2), bulkTicket(3)];
  const reads = heldListReads();
  await renderBulk({
    find_tickets: reads.answer(() => stored),
    show_ticket: (args: { reference: string }) =>
      stored.find((ticket) => ticket.reference === args.reference),
    bulk_status: (args: { references: string[]; status: string }) => {
      reads.hold();
      return commit(stored, args.references, { status: args.status });
    },
  });
  fireEvent.click(screen.getByRole("button", { name: /Third/ }));
  await settleTurns();
  fireEvent.change(screen.getByRole("textbox", { name: "Title" }), {
    target: { value: "Keep my draft" },
  });
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ2" }));
  openMenu("Status of selected tickets");
  fireEvent.click(screen.getByRole("menuitem", { name: "Done" }));
  await settleTurns();
  expect(rowStatus(/First/)).toBe("Done");
  expect(rowStatus(/Second/)).toBe("Done");
  expect(rowStatus(/Third/)).toBe("Todo");
  const title = () => screen.getByRole("textbox", { name: "Title" });
  expect(title()).toHaveProperty("value", "Keep my draft");
  await reads.release();
  expect(title()).toHaveProperty("value", "Keep my draft");
  expect(rowStatus(/Third/)).toBe("Todo");
  restoreToken();
});

test("a rejected batch changes no row and keeps the selection", async () => {
  await renderBulk({
    find_tickets: () => [bulkTicket(1), bulkTicket(2)],
    bulk_status: () => {
      throw { code: "batch_operation", index: 1, message: "T-KQ2 is trashed" };
    },
  });
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ2" }));
  openMenu("Status of selected tickets");
  fireEvent.click(screen.getByRole("menuitem", { name: "Done" }));
  await settleTurns();
  expect(rowStatus(/First/)).toBe("Todo");
  expect(rowStatus(/Second/)).toBe("Todo");
  expect(screen.getByText("2 selected")).toBeTruthy();
});

test("a Drive download that replaces the Workspace drops the old selection and a failed bulk change", async () => {
  const sent: string[] = [];
  let downloaded = false;
  await renderReplaceable({
    find_tickets: () => [bulkTicket(1), bulkTicket(2)],
    sync_status: syncStatus({
      connection: "choosing",
      folder: null,
      state: "saved_locally",
      last_synced_at: null,
    }),
    sync_settings: syncSettings(),
    sync_setup_options: driveOptions,
    sync_download_workspace: () => {
      downloaded = true;
      return { ...syncStatus(), safety_backup: "/ticketd/safety.sqlite3" };
    },
    bulk_status: (args: { requestId: string }) => {
      sent.push(args.requestId);
      throw { code: "unavailable", message: "lost reply" };
    },
  });
  const turn = () =>
    act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ2" }));
  openMenu("Status of selected tickets");
  fireEvent.click(screen.getByRole("menuitem", { name: "Done" }));
  await turn();
  expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  await turn();
  fireEvent.click(
    within(
      screen.getByRole("navigation", { name: "Settings sections" }),
    ).getByRole("button", { name: "Workspace sync" }),
  );
  for (let i = 0; i < 3; i += 1) await turn();
  fireEvent.click(
    screen.getByRole("radio", { name: /Join “ticketd · other”/ }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Join…" }));
  await turn();
  fireEvent.click(
    within(
      screen.getByRole("dialog", { name: "Replace this Workspace?" }),
    ).getByRole("button", { name: "Replace Workspace" }),
  );
  for (let i = 0; i < 4; i += 1) await turn();
  expect(downloaded).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: /Back to All tickets/ }));
  for (let i = 0; i < 2; i += 1) await turn();

  // The old selection and the batch it sent belong to the replaced Workspace.
  expect(screen.queryByText("2 selected")).toBeNull();
  expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
  expect(sent).toHaveLength(1);
});

test("a restore reads the list once, during the restore", async () => {
  const backup = "/tmp/restore-once.ticketd-backup";
  const summary = {
    last_change: null,
    tickets: 1,
    documents: 0,
    activities: 0,
    evidence: 0,
    projects: 0,
    plans: 0,
  };
  let lists = 0;
  await renderReplaceable({
    find_tickets: () => {
      lists += 1;
      return [bulkTicket(1)];
    },
    restore_points: {
      points: [
        {
          path: backup,
          kind: "safety",
          saved_at: "2026-11-01T00:00:00Z",
          size_bytes: 1024,
          summary: null,
          problem: null,
        },
      ],
      total_bytes: 1024,
    },
    inspect_backup: {
      path: backup,
      current: summary,
      check: { status: "valid", format_version: 19, summary },
    },
    restore_workspace: { safety_path: "/tmp/safety.sqlite3" },
    draft_retentions: [],
    draft_cutover_pending: false,
  });
  const turn = () =>
    act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
  fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  await act(async () => {
    await vi.dynamicImportSettled();
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(
    within(
      screen.getByRole("navigation", { name: "Settings sections" }),
    ).getByRole("button", { name: "Backups & export" }),
  );
  for (let i = 0; i < 3; i += 1) await turn();
  fireEvent.click(screen.getByRole("button", { name: /^Restore…/ }));
  await act(async () => {
    await vi.dynamicImportSettled();
  });
  for (let i = 0; i < 4; i += 1) await turn();
  const before = lists;
  fireEvent.click(screen.getByRole("button", { name: "Replace Workspace" }));
  await act(async () => {
    await vi.dynamicImportSettled();
  });
  for (let i = 0; i < 12; i += 1) await turn();
  expect(screen.getByText("Workspace restored")).toBeTruthy();
  expect(lists - before).toBe(1);
});

test("a restore plays the launch cascade once, after the new Workspace's change token is read and the old reads are dropped", async () => {
  const backup = "/tmp/restore-launch.ticketd-backup";
  const summary = {
    last_change: null,
    tickets: 1,
    documents: 0,
    activities: 0,
    evidence: 0,
    projects: 0,
    plans: 0,
  };
  const order: string[] = [];
  vi.mocked(launch).mockReset();
  vi.mocked(launch).mockImplementation(() => void order.push("launch"));
  const nextToken = bridge.token.next;
  bridge.token.next = () => {
    order.push("token");
    return nextToken();
  };
  await renderReplaceable({
    find_tickets: () => [bulkTicket(1)],
    restore_points: {
      points: [
        {
          path: backup,
          kind: "safety",
          saved_at: "2026-11-01T00:00:00Z",
          size_bytes: 1024,
          summary: null,
          problem: null,
        },
      ],
      total_bytes: 1024,
    },
    inspect_backup: {
      path: backup,
      current: summary,
      check: { status: "valid", format_version: 19, summary },
    },
    restore_workspace: { safety_path: "/tmp/safety.sqlite3" },
    draft_retentions: [],
    draft_cutover_pending: false,
  });
  const turn = () =>
    act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
  // The window opening played it once.
  expect(order.filter((step) => step === "launch")).toHaveLength(1);
  fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  await act(async () => {
    await vi.dynamicImportSettled();
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(
    within(
      screen.getByRole("navigation", { name: "Settings sections" }),
    ).getByRole("button", { name: "Backups & export" }),
  );
  for (let i = 0; i < 3; i += 1) await turn();
  fireEvent.click(screen.getByRole("button", { name: /^Restore…/ }));
  await act(async () => {
    await vi.dynamicImportSettled();
  });
  for (let i = 0; i < 4; i += 1) await turn();
  const before = order.length;
  fireEvent.click(screen.getByRole("button", { name: "Replace Workspace" }));
  await act(async () => {
    await vi.dynamicImportSettled();
  });
  for (let i = 0; i < 12; i += 1) await turn();
  bridge.token.next = nextToken;
  expect(screen.getByText("Workspace restored")).toBeTruthy();
  // One launch, after the new Workspace's token was read (the first step of
  // dropping the old reads), never before it.
  const after = order.slice(before);
  expect(after.filter((step) => step === "launch")).toHaveLength(1);
  expect(after.indexOf("token")).toBeGreaterThanOrEqual(0);
  expect(after.indexOf("launch")).toBeGreaterThan(after.lastIndexOf("token"));
});

test("a completed Workspace restore clears Chat drafts even when recovery cannot refresh", async () => {
  const { ChatClientContext } = await import("@/features/chats/client");
  const { chatState, createMockChatClient } =
    await import("@/features/chats/mock-client");
  const { draftOf } = await import("@/features/chats/drafts");
  const { addQuote } = await import("@/features/chats/quotes");
  const chatId = "restored-common";
  const client = createMockChatClient({
    chats: [
      { chat: chatState({ id: chatId, title: "Common Chat" }), items: [] },
    ],
  });
  const summaries = await client.listAttentionChats();
  let finishSummaries!: (rows: typeof summaries) => void;
  const oldSummaryRead = new Promise<typeof summaries>((resolve) => {
    finishSummaries = resolve;
  });
  const list = vi.spyOn(client, "listAttentionChats");
  const lateSummaries = {
    ...summaries,
    active: summaries.active.map((row) => ({
      ...row,
      title: "Old Workspace Chat",
    })),
  };
  vi.spyOn(client, "captureAttachment").mockResolvedValue({
    name: "old.txt",
    dataUrl: "data:text/plain;base64,b2xk",
  });
  let finish!: (value: Awaited<ReturnType<typeof client.createChat>>) => void;
  const creating = new Promise<Awaited<ReturnType<typeof client.createChat>>>(
    (resolve) => {
      finish = resolve;
    },
  );
  const create = vi.spyOn(client, "createChat").mockReturnValueOnce(creating);
  const backup = "/tmp/chat-restore.ticketd-backup";
  const summary = {
    last_change: null,
    tickets: 0,
    documents: 0,
    activities: 0,
    evidence: 0,
    projects: 0,
    plans: 0,
  };
  let replaced = false;
  let refreshStarted = false;
  let failRefresh!: (reason: Error) => void;
  const refreshing = new Promise<never>((_, reject) => {
    failRefresh = reject;
  });
  const handlers: Record<string, unknown> = {
    restore_points: {
      points: [
        {
          path: backup,
          kind: "safety",
          saved_at: "2026-11-01T00:00:00Z",
          size_bytes: 1024,
          summary: null,
          problem: null,
        },
      ],
      total_bytes: 1024,
    },
    inspect_backup: {
      path: backup,
      current: summary,
      check: { status: "valid", format_version: 19, summary },
    },
    restore_workspace: () => {
      replaced = true;
      return { safety_path: "/tmp/safety.sqlite3" };
    },
    draft_retentions: () => {
      if (replaced) {
        refreshStarted = true;
        return refreshing;
      }
      return [];
    },
    draft_cutover_pending: false,
  };
  bridge.invoke.mockImplementation((command: string, args?: never) => {
    if (!(command in handlers)) return bridgeDefault(command, args);
    const handler = handlers[command];
    return typeof handler === "function" ? handler(args) : handler;
  });
  render(
    <DraftRecoveryProvider>
      <ChatClientContext value={client}>
        <App />
      </ChatClientContext>
    </DraftRecoveryProvider>,
  );
  const chat = () => screen.findByRole("button", { name: /^Common Chat,/ });
  fireEvent.click(await screen.findByRole("button", { name: "Chats" }));
  fireEvent.click(await chat());
  const message = () => screen.findByRole("textbox", { name: /Message/ });
  fireEvent.change(await message(), { target: { value: "Old Chat draft" } });
  await act(async () => {
    addQuote(chatId, {
      source: "Old workspace",
      text: "Old quoted words",
      record: null,
    });
    fireEvent.change(screen.getByLabelText("Choose files to attach"), {
      target: { files: [new File(["old"], "old.txt", { type: "text/plain" })] },
    });
  });
  expect(screen.getByRole("button", { name: "Remove old.txt" })).toBeTruthy();
  const oldDraft = draftOf(client, chatId);

  fireEvent.click(screen.getByRole("button", { name: "New Chat" }));
  fireEvent.change(
    await screen.findByRole("textbox", {
      name: "Describe a task or ask a question",
    }),
    {
      target: { value: "Earlier pending create" },
    },
  );
  await waitFor(() =>
    expect(screen.getByRole("button", { name: "Start Chat" })).toHaveProperty(
      "disabled",
      false,
    ),
  );
  fireEvent.click(screen.getByRole("button", { name: "Start Chat" }));
  expect(create).toHaveBeenCalledTimes(1);

  list.mockClear();
  list.mockReturnValueOnce(oldSummaryRead);
  await act(async () => client.patch(chatId, { title: "Common Chat" }));
  expect(list).toHaveBeenCalledTimes(1);

  fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  fireEvent.click(
    within(
      await screen.findByRole("navigation", { name: "Settings sections" }),
    ).getByRole("button", { name: "Backups & export" }),
  );
  fireEvent.click(await screen.findByRole("button", { name: /^Restore…/ }));
  fireEvent.click(
    await screen.findByRole("button", { name: "Replace Workspace" }),
  );
  await waitFor(() => expect(refreshStarted).toBe(true));
  expect(draftOf(client, chatId)).not.toBe(oldDraft);
  await act(async () => finish({ chat_id: chatId, send_error: "Too late" }));
  expect(draftOf(client, chatId).snapshot().text).toBe("");
  await act(async () => failRefresh(new Error("Recovery refresh failed")));
  expect(
    await screen.findByText(
      "The restore finished. Restart ticketd to see the restored data.",
    ),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Done" }));

  fireEvent.click(
    await screen.findByRole("button", { name: /Back to Chats/i }),
  );
  expect(
    await screen.findByRole("textbox", {
      name: "Describe a task or ask a question",
    }),
  ).toHaveProperty("value", "");
  fireEvent.click(await chat());
  expect(await message()).toHaveProperty("value", "");
  await act(async () => finishSummaries(lateSummaries));
  expect(
    screen.queryByRole("button", { name: /^Old Workspace Chat,/ }),
  ).toBeNull();
  expect(await chat()).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Remove old.txt" })).toBeNull();
  expect(screen.queryByText("Old quoted words")).toBeNull();
  expect(screen.queryByText(/Too late/)).toBeNull();
});

test("sets an Plan in one request and shows how many selected tickets already have each", async () => {
  const changes: unknown[] = [];
  await renderBulk({
    find_tickets: () => [
      bulkTicket(1, { plan_id: "e1" }),
      bulkTicket(2),
      bulkTicket(3),
    ],
    list_plans: () => [
      { id: "e1", name: "Launch", archived: false },
      { id: "e2", name: "Polish", archived: false },
      { id: "e3", name: "Old", archived: true },
    ],
    bulk_change: (args: { change: unknown }) => {
      changes.push(args.change);
      return [];
    },
  });
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  openMenu("More selected ticket actions");
  fireEvent.click(screen.getByRole("menuitem", { name: "Select all 3" }));
  openMenu("Plan of selected tickets");
  expect(screen.getByRole("menuitem", { name: "Launch 1 of 3" })).toBeTruthy();
  expect(screen.getByRole("menuitem", { name: "Polish 0 of 3" })).toBeTruthy();
  expect(screen.queryByRole("menuitem", { name: /Old/ })).toBeNull();
  fireEvent.click(screen.getByRole("menuitem", { name: "Polish 0 of 3" }));
  await act(async () => {});
  expect(changes).toEqual([{ plan_id: "e2" }]);
});

test("removes a Plan and removes a tag from the direct controls", async () => {
  const changes: unknown[] = [];
  await renderBulk({
    find_tickets: () => [bulkTicket(1, { plan_id: "e1", tags: ["old"] })],
    bulk_change: (args: { change: unknown }) => {
      changes.push(args.change);
      return [];
    },
  });
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  openMenu("Plan of selected tickets");
  fireEvent.click(screen.getByRole("menuitem", { name: "Remove from Plan" }));
  await act(async () => {});
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  openMenu("Tags of selected tickets");
  expect(screen.queryByRole("menuitem", { name: /Add or remove/ })).toBeNull();
  fireEvent.click(screen.getByRole("menuitem", { name: "Remove tag…" }));
  await act(async () => {});
  const dialog = screen.getByRole("dialog", { name: "Remove tag" });
  expect(within(dialog).queryByRole("button", { name: "Add tag" })).toBeNull();
  fireEvent.change(within(dialog).getByLabelText("Search tags"), {
    target: { value: "old" },
  });
  fireEvent.click(within(dialog).getByRole("option", { name: "old" }));
  fireEvent.click(within(dialog).getByRole("button", { name: "Remove tag" }));
  await act(async () => {});
  expect(changes).toEqual([{ plan_id: null }, { remove_tags: ["old"] }]);
});

test("Tags has a separate Add tag action", async () => {
  const changes: unknown[] = [];
  await renderBulk({
    find_tickets: () => [bulkTicket(1)],
    search_tags: ["needs-review", "ui"],
    bulk_change: (args: { change: unknown }) => {
      changes.push(args.change);
      return [];
    },
  });
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  openMenu("Tags of selected tickets");
  fireEvent.click(screen.getByRole("menuitem", { name: "Add tag…" }));
  await act(async () => {});
  const dialog = screen.getByRole("dialog", { name: "Add tag" });
  expect(
    within(dialog).getByRole("option", { name: "needs-review" }),
  ).toBeTruthy();
  expect(within(dialog).queryByText("No tags yet")).toBeNull();
  expect(
    within(dialog).queryByRole("button", { name: "Remove tag" }),
  ).toBeNull();
  fireEvent.change(within(dialog).getByLabelText("Search tags"), {
    target: { value: "new" },
  });
  fireEvent.click(within(dialog).getByRole("option", { name: "Create “new”" }));
  fireEvent.click(within(dialog).getByRole("button", { name: "Add tag" }));
  await act(async () => {});
  expect(changes).toEqual([{ add_tags: ["new"] }]);
});

test("the status menu counts tickets per status and checks the one all share", async () => {
  await renderBulk({
    find_tickets: () => [
      bulkTicket(1),
      bulkTicket(2),
      bulkTicket(3, { status: "Done" }),
    ],
  });
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ2" }));
  openMenu("Status of selected tickets");
  expect(screen.getByText("Set status for 2 tickets")).toBeTruthy();
  const todo = screen.getByRole("menuitem", { name: /^Todo/ });
  // Every selected ticket is Todo: a check, and no "both" or "all" word.
  expect(todo.textContent).toBe("Todo");
  expect(todo.querySelector("svg.bulk-status-check")).not.toBeNull();
  expect(screen.getByRole("menuitem", { name: "Done" })).toBeTruthy();
  fireEvent.keyDown(document.activeElement ?? document.body, {
    key: "Escape",
  });
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ3" }));
  openMenu("Status of selected tickets");
  const mixed = screen.getByRole("menuitem", { name: /^Todo/ });
  expect(mixed.textContent).toContain("2 of 3");
  expect(mixed.querySelector("svg.bulk-status-check")).toBeNull();
});

test("Escape clears the selection and the bar shows the shortcut", async () => {
  await renderBulk({ find_tickets: () => [bulkTicket(1)] });
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  expect(
    screen
      .getByRole("button", { name: "Clear selection" })
      .getAttribute("aria-keyshortcuts"),
  ).toBe("Escape");
  fireEvent.keyDown(document.body, { key: "Escape" });
  expect(screen.queryByText("1 selected")).toBeNull();
});

test("a selection ends when the filters change, and the bar can be skipped to", async () => {
  await renderBulk({ find_tickets: () => [bulkTicket(1), bulkTicket(2)] });
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  expect(screen.getByText("1 selected")).toBeTruthy();
  const skip = screen.getByRole("link", { name: "Skip to selection actions" });
  fireEvent.click(skip);
  expect(document.activeElement).toBe(
    screen.getByRole("region", { name: "Bulk edit" }),
  );
  await chooseFilter("Status", "Todo");
  await act(async () => {
    await vi.advanceTimersByTimeAsync(400);
  });
  expect(screen.queryByText("1 selected")).toBeNull();
  expect(
    screen.queryByRole("link", { name: "Skip to selection actions" }),
  ).toBeNull();
});

test("the list header stays outside the scroller that holds the rows", async () => {
  await renderBulk({
    find_tickets: () => [bulkTicket(1), bulkTicket(2)],
    count_tickets: counted({ todo: 120 }),
  });
  const scroller = document.querySelector(".ticket-scroll");
  expect(scroller).toBeTruthy();
  // Title, toolbar and source tabs stay fixed; rows and paging scroll under them.
  expect(
    scroller?.contains(screen.getByRole("heading", { name: "All tickets" })),
  ).toBe(false);
  expect(scroller?.contains(document.querySelector(".ticket-rows"))).toBe(true);
  expect(
    scroller?.contains(
      screen.getByRole("button", { name: "Show 50 more tickets" }),
    ),
  ).toBe(true);
});

test("totals and group counts describe the whole result, not the loaded page", async () => {
  await renderBulk({
    find_tickets: () => [
      bulkTicket(1, { status: "In progress", availability: null }),
      bulkTicket(2),
    ],
    count_tickets: ({ filter }: { filter: { availability: string | null } }) =>
      filter.availability
        ? counted({ todo: filter.availability === "Ready" ? 118 : 1 })
        : counted({ in_progress: 1, todo: 119 }),
  });
  expect(screen.getByRole("heading", { name: "All tickets" })).toBeTruthy();
  expect(
    screen.getByText("120", {
      selector: '.ui-pane-header [data-slot="count"] span',
    }),
  ).toBeTruthy();
  // The Todo header counts all 119 in the result, not the one shown.
  expect(screen.getByText("119")).toBeTruthy();
  // One paging pattern: "Show 50 more" under the rows (P17).
  expect(
    screen.getByRole("button", { name: "Show 50 more tickets" }),
  ).toBeTruthy();
  expect(screen.queryByText(/Showing 1–2/)).toBeNull();
  // The list is requested in workflow order and counted with the same filter.
  const asked = bridge.invoke.mock.calls
    .filter(([command]) => command === "find_tickets")
    .map(([, args]) => args.filter.order);
  expect(new Set(asked)).toEqual(new Set(["Workflow"]));
  const countCall = bridge.invoke.mock.calls.find(
    // The Projects page counts tickets without a project; skip that one.
    ([command, args]) =>
      command === "count_tickets" &&
      args.filter.unlinked === false &&
      args.filter.availability === null,
  );
  expect(countCall?.[1].filter.order).toBe("Workflow");
});

test("empty ticket scopes follow one header rule without redundant captions", async () => {
  await renderBulk({});
  for (const key of ["a", "r", "p"]) {
    fireEvent.keyDown(document.body, { key: "g" });
    fireEvent.keyDown(document.body, { key });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    const header = document
      .getElementById("tickets-heading")!
      .closest<HTMLElement>('[data-slot="pane-header"]')!;
    expect(
      within(header).queryByRole("button", { name: "Filters" }),
    ).toBeNull();
    expect(
      within(header).queryByRole("button", { name: /^Display/ }),
    ).toBeNull();
  }
});

test("Ready and Blocked shortcuts count and toggle within the selected Plan", async () => {
  const ready = bulkTicket(1, { plan_id: "launch", availability: "Ready" });
  const blocked = bulkTicket(2, { plan_id: "launch", availability: "Blocked" });
  const other = bulkTicket(3, { plan_id: "later", availability: "Ready" });
  const matching = ({
    filter,
  }: {
    filter: { plan: string | null; availability: string | null };
  }) =>
    [ready, blocked, other].filter(
      (ticket) =>
        (!filter.plan || ticket.plan_id === filter.plan) &&
        (!filter.availability || ticket.availability === filter.availability),
    );
  await renderBulk({
    find_tickets: matching,
    count_tickets: (args: Parameters<typeof matching>[0]) =>
      counted({ todo: matching(args).length }),
    list_plans: [{ id: "launch", name: "Launch", archived: false }],
  });
  await chooseFilter("Plan", "Launch");
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  const header = within(
    screen.getByRole("heading", { name: "All tickets" }).closest("header")!,
  );
  const shortcut = (name: string) =>
    header.getByRole("button", { name: `Filter by ${name}, 1 ticket` });
  expect(shortcut("Ready").getAttribute("aria-pressed")).toBe("false");
  expect(shortcut("Blocked").getAttribute("aria-pressed")).toBe("false");

  const row = (reference: string) =>
    screen.queryByRole("button", { name: new RegExp(reference) });
  for (const [name, visible, hidden] of [
    ["Ready", ready, blocked],
    ["Blocked", blocked, ready],
  ] as const) {
    fireEvent.click(shortcut(name));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(shortcut(name).getAttribute("aria-pressed")).toBe("true");
    expect(row(visible.reference)).toBeTruthy();
    expect(row(hidden.reference)).toBeNull();
    expect(row(other.reference)).toBeNull();
  }
  fireEvent.click(shortcut("Blocked"));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(shortcut("Blocked").getAttribute("aria-pressed")).toBe("false");
  expect(
    screen.getByRole("button", { name: "Remove Plan filter" }),
  ).toBeTruthy();
  expect(row(ready.reference)).toBeTruthy();
  expect(row(blocked.reference)).toBeTruthy();
  expect(row(other.reference)).toBeNull();
});

test("the source filter narrows list and counts together without a header Refresh", async () => {
  const github = bulkTicket(1, {
    source: {
      provider: "github",
      provider_name: "GitHub",
      place: "acme/api",
      place_label: "acme / api",
      number: "#98",
      status_choices: ["Todo", "In progress", "In review"],
      id: "9",
      locator: "acme/api#98",
      display: "acme/api#98",
      url: "https://github.com/acme/api/issues/98",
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
  });
  await renderBulk({
    find_tickets: () => [github],
    count_tickets: counted({ todo: 1 }),
    count_by_source: { all: 3, local: 2, providers: { github: 1 } },
    list_sources: [
      {
        connector: {
          provider: "github",
          name: "GitHub",
          contract_version: 1,
          capabilities: ["discover", "fetch"],
          schema: { fields: [] },
        },
        saved: {
          provider: "github",
          config: {},
          account: "octo",
          saved_at: "2026-02-01T00:00:00Z",
        },
      },
    ],
    refresh_sources: {
      imported: ["T-KQ1"],
      updated: [],
      unchanged: 0,
      failures: [],
      refreshed_at: "2026-02-01T00:00:00Z",
    },
  });
  const filter = screen.getByRole("radiogroup", { name: "Ticket source" });
  expect(
    within(filter)
      .getAllByRole("radio")
      .map((radio) => radio.textContent),
  ).toEqual(["All 3", "GitHub 1", "Local 2"]);
  expect(screen.getByText("#98")).toBeTruthy();
  fireEvent.click(within(filter).getByRole("radio", { name: /GitHub/ }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  const sourceOf = (command: string) =>
    bridge.invoke.mock.calls
      .filter(([name]) => name === command)
      .map(([, args]) => args.filter.source)
      .at(-1);
  expect(sourceOf("find_tickets")).toEqual({ Provider: "github" });
  expect(sourceOf("count_tickets")).toEqual({ Provider: "github" });
  expect(screen.queryByRole("button", { name: "Refresh" })).toBeNull();
});

test("the sidebar popup follows persisted source health and keeps the list", async () => {
  let health: SourceHealth = {
    refreshing: false,
    sources: [
      {
        provider: "github",
        connection_id: "github-2",
        last_attempt_at: "2026-02-01T00:10:00Z",
        last_refreshed_at: "2026-02-01T00:00:00Z",
        error: { code: "unavailable", message: "Network is down." },
        failing_since: "2026-02-01T00:10:00Z",
        retry_after: null,
        unavailable_tickets: 1,
        health: "unavailable",
        partial_message: null,
      },
    ],
  };
  await renderBulk({
    find_tickets: () => [bulkTicket(1)],
    count_tickets: counted({ todo: 1 }),
    list_sources: [
      {
        ...githubWireSource,
        saved: {
          provider: "github",
          id: "github-2",
          config: { repositories: ["o/r"] },
          account: "octo",
          saved_at: "2026-02-01T00:00:00Z",
        },
      },
    ],
    source_health: () => health,
  });
  fireEvent.click(screen.getByRole("button", { name: /Sync status:/ }));
  const sources = screen.getByRole("region", { name: "Ticket sources" });
  expect(
    within(sources).getByRole("button", {
      name: "GitHub",
      description: "Unavailable",
    }),
  ).toBeTruthy();
  // The failure keeps the saved ticket list visible.
  expect(screen.getByText("First")).toBeTruthy();
  health = {
    refreshing: false,
    sources: [
      {
        provider: "github",
        connection_id: "github-2",
        last_attempt_at: "2026-02-01T00:20:00Z",
        last_refreshed_at: "2026-02-01T00:20:00Z",
        error: null,
        failing_since: null,
        retry_after: null,
        unavailable_tickets: 0,
        health: "synced",
        partial_message: null,
      },
    ],
  };
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2100);
  });
  expect(
    within(sources).getByRole("button", { name: "GitHub", description: /ago/ }),
  ).toBeTruthy();
});

test("the header counts within a status while J and K walk the whole list", async () => {
  const tickets = [
    bulkTicket(2, { status: "In progress", availability: null }),
    bulkTicket(1),
    bulkTicket(3),
  ];
  await renderBulk({
    find_tickets: () => tickets,
    show_ticket: (args: { reference: string }) =>
      tickets.find((item) => item.reference === args.reference),
    count_tickets: counted({ in_progress: 1, todo: 2 }),
  });
  fireEvent.click(screen.getByRole("button", { name: /First/ }));
  await act(async () => {});
  expect(screen.getByText("1 of 2 todo")).toBeTruthy();
  fireEvent.keyDown(screen.getByRole("heading", { name: "T-KQ1" }), {
    key: "j",
  });
  await act(async () => {});
  expect(screen.getByText("2 of 2 todo")).toBeTruthy();
  expect(
    (screen.getByRole("button", { name: "Next ticket" }) as HTMLButtonElement)
      .disabled,
  ).toBe(true);
  fireEvent.keyDown(screen.getByRole("heading", { name: "T-KQ3" }), {
    key: "k",
  });
  fireEvent.keyDown(screen.getByRole("heading", { name: "T-KQ1" }), {
    key: "k",
  });
  await act(async () => {});
  expect(screen.getByText("1 of 1 in progress")).toBeTruthy();
  expect(
    screen.getByRole("button", { name: /Second/ }).getAttribute("aria-pressed"),
  ).toBe("true");
});

test("a status move between groups keeps the selected ticket, its draft, and focus", async () => {
  let tickets: (Omit<ReturnType<typeof bulkTicket>, "availability"> & {
    availability: string | null;
  })[] = [bulkTicket(1)];
  await renderBulk({
    find_tickets: () => tickets,
    show_ticket: () => tickets[0],
    count_tickets: () =>
      counted({ [tickets[0]?.status === "Done" ? "done" : "todo"]: 1 }),
  });
  fireEvent.click(screen.getByRole("button", { name: /First/ }));
  await act(async () => {});
  const title = screen.getByRole("textbox", { name: "Title" });
  title.focus();
  fireEvent.change(title, { target: { value: "My unsaved title" } });
  tickets = [{ ...bulkTicket(1), status: "Done", availability: null }];
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  expect(screen.getByRole("heading", { name: "Todo" })).toBeTruthy();
  expect(screen.queryByRole("heading", { name: "Done" })).toBeNull();
  expect(
    screen.getByRole("button", { name: /First/ }).getAttribute("aria-pressed"),
  ).toBe("true");
  expect(document.activeElement).toBe(
    screen.getByRole("textbox", { name: "Title" }),
  );
  expect(screen.getByRole("textbox", { name: "Title" })).toHaveProperty(
    "value",
    "My unsaved title",
  );
});

test("a group's Add action starts a ticket in that status", async () => {
  await renderBulk({
    find_tickets: () => [
      bulkTicket(1, { status: "In review", availability: null }),
    ],
    count_tickets: counted({ in_review: 1 }),
  });
  fireEvent.click(screen.getByRole("button", { name: "Add In review ticket" }));
  await act(async () => {});
  const dialog = screen.getByRole("dialog", { name: "New ticket" });
  expect(
    within(dialog).getByRole("button", { name: "Status: In review" }),
  ).toBeTruthy();
});

test("the Duplicate group's Add action chooses a ticket and then reviews its canonical ticket", async () => {
  const duplicate = bulkTicket(1, { status: "Duplicate", availability: null });
  await renderBulk({
    find_tickets: () => [duplicate],
    count_tickets: counted({ duplicate: 1 }),
    search_tickets: () => [
      duplicate,
      bulkTicket(4, { title: "Trashed", trashed: true, availability: null }),
      bulkTicket(2),
    ],
    show_ticket: () => bulkTicket(3),
  });
  fireEvent.click(
    screen.getByRole("button", { name: "Mark a ticket as duplicate…" }),
  );
  await act(async () => {});
  const dialog = screen.getByRole("dialog", {
    name: "Mark a ticket as duplicate",
  });
  const search = within(dialog).getByLabelText(
    "Search tickets by title or reference",
  );
  fireEvent.change(search, { target: { value: "T-KQ3" } });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(200);
  });
  const matches = within(dialog).getAllByRole("option");
  expect(matches).toHaveLength(2);
  expect(matches[0]?.textContent).toContain("T-KQ3");
  expect(matches[1]?.textContent).toContain("T-KQ2");

  fireEvent.change(search, { target: { value: "second" } });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(200);
  });
  fireEvent.click(within(dialog).getByRole("option", { name: /Second/ }));
  fireEvent.click(within(dialog).getByRole("button", { name: "Continue" }));
  await act(async () => {});
  const review = screen.getByRole("dialog", {
    name: "Mark T-KQ2 as a duplicate",
  });
  expect(
    within(review).getByText(/T-KQ2 keeps its description and history/),
  ).toBeTruthy();
  // The cursor is where the next answer goes, not on the dialog's frame.
  expect(document.activeElement).toBe(
    within(review).getByLabelText("Canonical ticket reference"),
  );
  // One flow: Cancel, and a primary that waits for the canonical ticket.
  expect(within(review).getByRole("button", { name: "Cancel" })).toBeTruthy();
  expect(
    (
      within(review).getByRole("button", {
        name: "Mark duplicate",
      }) as HTMLButtonElement
    ).disabled,
  ).toBe(true);
  // Nothing is marked until the review names a canonical ticket.
  expect(bridge.invoke).not.toHaveBeenCalledWith(
    "change_ticket",
    expect.anything(),
  );
});

test("Next at the end of a page opens the first ticket of the next page", async () => {
  const page = (offset: number, size: number) =>
    Array.from({ length: size }, (_, index) => ({
      ...bulkTicket(1),
      id: String(offset + index + 1),
      reference: `T-KQ${offset + index + 1}`,
      title: `Ticket ${offset + index + 1}`,
    }));
  const rows = (offset: number) => page(offset, offset === 0 ? 50 : 10);
  let offset = 0;
  await renderBulk({
    find_tickets: (args: { filter: { offset: number } }) => {
      offset = args.filter.offset;
      return rows(offset);
    },
    show_ticket: (args: { reference: string }) => ({
      ...bulkTicket(1),
      id: args.reference,
      reference: args.reference,
      title: args.reference,
    }),
    count_tickets: counted({ todo: 60 }),
  });
  fireEvent.click(screen.getByRole("button", { name: /Ticket 50/ }));
  await act(async () => {});
  expect(screen.getByText("50 of 60 todo")).toBeTruthy();
  const nextTicket = screen.getByRole("button", { name: "Next ticket" });
  nextTicket.focus();
  fireEvent.click(nextTicket);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(10);
  });
  expect(offset).toBe(50);
  expect(screen.getByText("51 of 60 todo")).toBeTruthy();
  // Keyboard focus stays on the control across the page edge.
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Next ticket" }),
  );
  expect(
    screen
      .getByRole("button", { name: /Ticket 51/ })
      .getAttribute("aria-pressed"),
  ).toBe("true");
});

test("Show more adds the next page under the rows and keeps the selection", async () => {
  const all = Array.from({ length: 51 }, (_, index) => ({
    ...bulkTicket(1),
    id: String(index + 1),
    reference: `T-KQ${index + 1}`,
    title: `Ticket ${index + 1}`,
  }));
  await renderBulk({
    find_tickets: (args: { filter: { offset: number } }) =>
      all.slice(args.filter.offset, args.filter.offset + 50),
    show_ticket: () => all[0],
    count_tickets: () => counted({ todo: 51 }),
  });
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  const more = screen.getByRole("button", { name: "Show 1 more tickets" });
  more.focus();
  fireEvent.click(more);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(10);
  });
  expect(screen.getByRole("button", { name: /Ticket 51/ })).toBeTruthy();
  expect(screen.queryByRole("button", { name: /Show \d+ more/ })).toBeNull();
  // Focus moves to the first new row, never to the document root (BD-09).
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: /Ticket 51/ }),
  );
  // Showing more is not a new view: the selection stays.
  expect(screen.getByText("1 selected")).toBeTruthy();
});

test.each([
  "later pages",
  "row layout",
  "a delay laying out List padding after Inbox",
  "manual scroll",
  "PageDown at the current scroll limit",
  "keyboard selection",
  "a shorter result and viewport resize",
  "a viewport resize that exposes the saved offset before row layout finishes",
  "a shorter viewport before row layout finishes",
  "a taller viewport before row layout finishes",
])(
  "All tickets keeps its saved Place when returning after %s",
  async (delay) => {
    const plan = { id: "P-launch", name: "Launch", archived: false };
    const all = Array.from({ length: 51 }, (_, index) =>
      bulkTicket(index + 1, { title: `Ticket ${index + 1}` }),
    );
    const shorter = delay === "a shorter result and viewport resize";
    const delayedPadding =
      delay === "a delay laying out List padding after Inbox";
    if (delayedPadding) viewportState.narrowViewport = true;
    let available = all.length;
    let viewportHeight = delayedPadding ? 852 : 824;
    let listPadding = delayedPadding ? 30 : 0;
    let extraHeight = 0;
    let holdLaterPages = false;
    let holdRowLayout = false;
    let releaseLaterPages: () => void = () => {};
    const laterPages = new Promise<void>((resolve) => {
      releaseLaterPages = resolve;
    });
    const list = () =>
      document.querySelector<HTMLElement>(
        ".ticket-scroll:not(.view-departing *)",
      )!;
    const rows = () => list().querySelectorAll("[data-ticket-reference]");
    const nativeScrollTop = Object.getOwnPropertyDescriptor(
      Element.prototype,
      "scrollTop",
    )!;
    const RealResizeObserver = window.ResizeObserver;
    let rowsResized: (() => void) | undefined;
    let paddingResized: (() => void) | undefined;
    let viewportResized: (() => void) | undefined;
    window.ResizeObserver = class extends RealResizeObserver {
      private readonly report: () => void;
      constructor(callback: ResizeObserverCallback) {
        super(callback);
        this.report = () => callback([], this);
      }
      override observe(target: Element, options?: ResizeObserverOptions) {
        super.observe(target);
        if (target.matches(".ticket-rows")) {
          rowsResized = this.report;
          if (options?.box === "border-box") paddingResized = this.report;
        }
        if (target.matches(".ticket-scroll")) viewportResized = this.report;
      }
      override disconnect() {
        super.disconnect();
        if (rowsResized === this.report) rowsResized = undefined;
        if (paddingResized === this.report) paddingResized = undefined;
        if (viewportResized === this.report) viewportResized = undefined;
      }
    };
    const clampScroll = vi
      .spyOn(Element.prototype, "scrollTop", "set")
      .mockImplementation(function (this: Element, top: number) {
        if (this.matches(".ticket-scroll")) {
          // WebView clamps until rows are both loaded and laid out.
          const listHeight = () => {
            const count = this.querySelectorAll(
              "[data-ticket-reference]",
            ).length;
            return (
              Math.min(count, holdRowLayout ? 50 : count) * 28 +
              extraHeight +
              listPadding
            );
          };
          if (!Object.hasOwn(this, "scrollHeight")) {
            Object.defineProperties(this, {
              clientHeight: { get: () => viewportHeight },
              scrollHeight: { get: listHeight },
            });
          }
          const content = this.querySelector(".ticket-rows");
          if (content && !Object.hasOwn(content, "offsetHeight"))
            Object.defineProperty(content, "offsetHeight", { get: listHeight });
          top = Math.min(
            top,
            Math.max(0, this.scrollHeight - this.clientHeight),
          );
          if (top !== this.scrollTop)
            requestAnimationFrame(() => fireEvent.scroll(this));
        }
        nativeScrollTop.set!.call(this, top);
      });
    const flush = async () => {
      await act(async () => {
        await vi.advanceTimersByTimeAsync(20);
      });
    };

    try {
      await renderReplaceable({
        list_plans: [plan],
        show_plan: { plan, members: [], documents: [], counts: counted({}) },
        find_tickets: async (args: {
          filter: { offset: number; plan?: string };
        }) => {
          if (args.filter.plan) return [];
          const { offset } = args.filter;
          if (holdLaterPages && offset > 0) await laterPages;
          return all.slice(offset, Math.min(offset + 50, available));
        },
        count_tickets: (args: { filter: { plan?: string } }) =>
          counted({ todo: args.filter.plan ? 0 : available }),
      });
      fireEvent.click(
        screen.getByRole("button", { name: "Show 1 more tickets" }),
      );
      await flush();
      expect(rows()).toHaveLength(51);
      await act(async () => {
        list().scrollTop = 600;
        list()
          .querySelector<HTMLElement>('[data-ticket-reference="T-KQ25"]')!
          .focus();
      });
      await flush();

      if (delayedPadding) {
        fireEvent.keyDown(document.activeElement!, { key: "g" });
        fireEvent.keyDown(document.activeElement!, { key: "i" });
      } else fireEvent.click(screen.getByRole("button", { name: /^Launch/ }));
      await flush();
      expect(
        screen.getByRole("heading", {
          name: delayedPadding ? "Inbox" : "Launch",
        }),
      ).toBeTruthy();
      if (shorter) available = 50;
      if (delay === "later pages" || shorter) {
        // Let the inactive result expire while its Place is still remembered.
        await act(async () => vi.advanceTimersByTime(61 * 60 * 1000));
        holdLaterPages = !shorter;
      } else if (delayedPadding) listPadding = 0;
      else holdRowLayout = true;

      if (delayedPadding) fireEvent.keyDown(window, altBack);
      else fireEvent.click(screen.getByRole("button", { name: "All tickets" }));
      await flush();
      expect(rows()).toHaveLength(holdLaterPages ? 50 : available);
      if (holdRowLayout || shorter || delayedPadding)
        expect(list().scrollTop).toBe(576);
      if (delay === "manual scroll") {
        fireEvent.wheel(list(), { deltaY: -376 });
        fireEvent.scroll(list(), { target: { scrollTop: 200 } });
      }
      if (
        delay === "keyboard selection" ||
        delay === "PageDown at the current scroll limit"
      ) {
        const row = list().querySelector<HTMLButtonElement>(
          '[data-ticket-reference="T-KQ25"]',
        )!;
        act(() => row.focus());
        expect(document.activeElement).toBe(row);
        if (delay === "keyboard selection") {
          fireEvent.keyDown(row, { key: " " });
          expect(row.closest("li")?.querySelector("input")).toHaveProperty(
            "checked",
            true,
          );
        } else fireEvent.keyDown(row, { key: "PageDown" });
      }
      if (shorter) {
        viewportHeight = 700;
        viewportResized?.();
        expect(list().scrollTop).toBe(576);
        extraHeight = 200;
      }
      if (
        delay ===
        "a viewport resize that exposes the saved offset before row layout finishes"
      ) {
        viewportHeight = 780;
        viewportResized?.();
        expect(list().scrollTop).toBe(576);
      }
      if (
        delay === "a shorter viewport before row layout finishes" ||
        delay === "a taller viewport before row layout finishes"
      ) {
        viewportHeight = delay.startsWith("a shorter viewport") ? 820 : 826;
        const scroller = list();
        // The browser clamps the current position if the viewport grows.
        const beforeResize = scroller.scrollTop;
        scroller.scrollTop = beforeResize;
        viewportResized?.();
        await flush();
        expect(scroller.scrollTop).toBe(viewportHeight === 820 ? 576 : 574);
      }
      holdRowLayout = false;
      if (delayedPadding) {
        // WebKit can lay out the padding after all rows have their final height.
        listPadding = 30;
        paddingResized?.();
      } else rowsResized?.();
      releaseLaterPages();
      await flush();

      expect(rows()).toHaveLength(available);
      const expected =
        shorter || delay === "PageDown at the current scroll limit"
          ? 576
          : delay === "manual scroll"
            ? 200
            : 600;
      expect(list().scrollTop).toBe(expected);
      expect(
        list().querySelectorAll('[data-ticket-reference][tabindex="0"]'),
      ).toHaveLength(1);
    } finally {
      releaseLaterPages();
      clampScroll.mockRestore();
      window.ResizeObserver = RealResizeObserver;
    }
  },
);

test("Select all reaches every matching ticket, beyond the listed page (list B-02)", async () => {
  await selectAllMatching(matchingTickets());
  expect(screen.getByText("51 selected")).toBeTruthy();
});

test.each(["checked tickets", "all matching tickets"])(
  "classifies %s from the bulk Tags menu in one request",
  async (mode) => {
    const checked = mode === "checked tickets";
    const changes: { references: string[]; change: unknown }[] = [];
    const handlers = {
      ticket_tag_vocabulary: {
        groups: [{ id: "type", name: "Type" }],
        tags: [
          { id: "bug", name: "bug", group_id: "type" },
          { id: "design", name: "design", group_id: "type" },
        ],
        read_only: false,
      },
      bulk_change: (args: (typeof changes)[number]) => {
        changes.push(args);
        return [];
      },
    };
    if (checked) {
      await renderBulk({
        ...handlers,
        find_tickets: [bulkTicket(1, { tags: ["bug"] }), bulkTicket(2)],
      });
      for (const reference of ["T-KQ1", "T-KQ2"]) {
        fireEvent.click(
          screen.getByRole("checkbox", { name: `Select ${reference}` }),
        );
      }
    } else {
      await selectAllMatching(matchingTickets(), handlers);
    }
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    openMenu("Tags of selected tickets");
    const group = screen.getByRole("menuitem", { name: "Type" });
    fireEvent.keyDown(group, { key: "ArrowRight" });
    const choice = screen.getByRole("menuitem", {
      name: checked ? "design" : "No type",
    });
    choice.focus();
    fireEvent.keyDown(choice, { key: "Enter" });
    await act(async () => {});
    expect(changes).toEqual([
      expect.objectContaining({
        references: checked
          ? ["T-KQ1", "T-KQ2"]
          : matchingTickets().map((ticket) => ticket.reference),
        change: {
          set_tag_group: {
            group_id: "type",
            tag_id: checked ? "design" : null,
          },
        },
      }),
    ]);
    expect(
      screen.getByText(
        checked
          ? "Set Type to design on 2 tickets"
          : "Cleared Type on 51 tickets",
      ),
    ).toBeTruthy();
  },
);

test("after Select all matching, the Status and Plan menus count every selected ticket, listed or not", async () => {
  // T-KQ51, beyond the listed page, is the one Done ticket; it and T-KQ1 are in Launch.
  const all = matchingTickets((index) => ({
    ...(index === 50 && { status: "Done" }),
    ...((index === 0 || index === 50) && { plan_id: "e1" }),
  }));
  await selectAllMatching(all, {
    list_plans: () => [{ id: "e1", name: "Launch", archived: false }],
  });
  openMenu("Status of selected tickets");
  expect(
    screen.getByRole("menuitem", { name: /^Todo\s*50 of 51$/ }),
  ).toBeTruthy();
  const done = screen.getByRole("menuitem", { name: /^Done\s*1 of 51$/ });
  fireEvent.keyDown(done, { key: "Escape" });
  openMenu("Plan of selected tickets");
  expect(screen.getByRole("menuitem", { name: "Launch 2 of 51" })).toBeTruthy();
});

test("the bulk counts follow a change made elsewhere and outlast a visit to the Inbox", async () => {
  const all = matchingTickets();
  await selectAllMatching(all);
  openMenu("Status of selected tickets");
  // Every selected ticket is Todo: a check, and no count.
  const todo = screen.getByRole("menuitem", { name: "Todo" });
  expect(todo.querySelector(".bulk-status-check")).toBeTruthy();
  fireEvent.keyDown(todo, { key: "Escape" });
  // An agent finishes T-KQ51, beyond the listed page; the next poll sees it.
  all[50] = { ...all[50]!, status: "Done" };
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  const expectCounts = () => {
    openMenu("Status of selected tickets");
    expect(
      screen.getByRole("menuitem", { name: /^Todo\s*50 of 51$/ }),
    ).toBeTruthy();
    const done = screen.getByRole("menuitem", { name: /^Done\s*1 of 51$/ });
    fireEvent.keyDown(done, { key: "Escape" });
  };
  expectCounts();
  // The Inbox takes the list's place; the selection and its counts outlast it.
  fireEvent.click(screen.getByRole("button", { name: /^Inbox/ }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(screen.getByRole("button", { name: "All tickets" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.getByText("51 selected")).toBeTruthy();
  expectCounts();
});

test("Shift-click selects the range from the last ticket toggled", async () => {
  await renderBulk({
    find_tickets: () => [bulkTicket(1), bulkTicket(2), bulkTicket(3)],
  });
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ3" }), {
    shiftKey: true,
  });
  expect(screen.getByText("3 selected")).toBeTruthy();
});

test("Board Retry restores its header total and each well through one shared refresh", async () => {
  const tickets = [
    bulkTicket(1),
    bulkTicket(2),
    bulkTicket(3, { status: "In progress" }),
  ];
  let fail = true;
  act(() => setPreference("ticketLayout", "board"));
  await renderBulk({
    find_tickets: ({ filter }: { filter: { status: string | null } }) => {
      if (fail) throw new Error("Initial Board read unavailable");
      return tickets.filter(
        (ticket) => !filter.status || ticket.status === filter.status,
      );
    },
    count_tickets: ({ filter }: { filter: { status: string | null } }) => {
      if (fail) throw new Error("Initial counts unavailable");
      return filter.status === "Todo"
        ? counted({ todo: 2 })
        : filter.status === "In progress"
          ? counted({ in_progress: 1 })
          : filter.status
            ? counted({})
            : counted({ todo: 2, in_progress: 1 });
    },
  });
  const header = screen
    .getByRole("heading", { name: "All tickets" })
    .closest("header")!;
  expect(within(header).queryByText("3", { exact: true })).toBeNull();
  const retry = screen.getAllByRole("button", { name: "Retry" })[0]!;
  fail = false;
  bridge.invoke.mockClear();
  fireEvent.click(retry);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(within(header).getByText("3", { exact: true })).toBeTruthy();
  expect(screen.getByRole("button", { name: /T-KQ1.*First/ })).toBeTruthy();
  const wellReads = bridge.invoke.mock.calls.filter(
    ([command, args]) =>
      command === "find_tickets" &&
      (args as { filter?: { status?: string } })?.filter?.status,
  );
  expect(wellReads).toHaveLength(6);
  const countReads = bridge.invoke.mock.calls.filter(
    ([command]) => command === "count_tickets",
  );
  expect(countReads).toEqual([
    ["count_tickets", { filter: expect.objectContaining({ status: null }) }],
  ]);
});

test("a failed Board status stays on its card with anchored Details and the same Retry intent", async () => {
  let tickets = [bulkTicket(1), bulkTicket(2)];
  let rejectSave: (reason: Error) => void = () => {};
  let fail = true;
  act(() => setPreference("ticketLayout", "board"));
  await renderBulk({
    find_tickets: ({ filter }: { filter: { status: string | null } }) =>
      tickets.filter(
        (ticket) => !filter.status || ticket.status === filter.status,
      ),
    count_tickets: ({ filter }: { filter: { status: string | null } }) =>
      counted({
        todo:
          filter.status && filter.status !== "Todo"
            ? 0
            : tickets.filter((ticket) => ticket.status === "Todo").length,
        in_progress:
          filter.status && filter.status !== "In progress"
            ? 0
            : tickets.filter((ticket) => ticket.status === "In progress")
                .length,
      }),
    show_ticket: ({ reference }: { reference: string }) =>
      tickets.find((ticket) => ticket.reference === reference),
    change_ticket: ({
      reference,
      patch,
    }: {
      reference: string;
      patch: { status: string };
    }) => {
      if (fail)
        return new Promise((_resolve, reject) => {
          rejectSave = reject;
        });
      tickets = tickets.map((ticket) =>
        ticket.reference === reference ? { ...ticket, ...patch } : ticket,
      );
      return tickets.find((ticket) => ticket.reference === reference);
    },
  });
  const next = screen.getByRole("button", { name: /T-KQ2.*Second/ });
  openMenu("Change status of T-KQ1, current status: Todo");
  fireEvent.click(screen.getByRole("menuitemradio", { name: "In progress" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  await act(async () => {
    rejectSave(new Error("SYNTHETIC_BOARD_SAVE_CAUSE"));
    await vi.advanceTimersByTimeAsync(0);
  });
  const failure = screen.getByRole("alert");
  expect(failure.textContent).toContain("Not saved");
  expect(failure.textContent).not.toContain("SYNTHETIC_BOARD_SAVE_CAUSE");
  expect(screen.getByRole("button", { name: /T-KQ2.*Second/ })).toBe(next);
  fireEvent.click(within(failure).getByRole("button", { name: "Details" }));
  const details = screen.getByRole("dialog", { name: "Failure details" });
  expect(within(details).getByText(/SYNTHETIC_BOARD_SAVE_CAUSE/)).toBeTruthy();
  fireEvent.keyDown(details, { key: "Escape" });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fail = false;
  fireEvent.click(
    screen.getByRole("button", { name: "Retry status change for T-KQ1" }),
  );
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  const writes = bridge.invoke.mock.calls.filter(
    ([command]) => command === "change_ticket",
  );
  expect(writes).toHaveLength(2);
  expect(writes[1]?.[1]).toEqual(writes[0]?.[1]);
  expect(screen.queryByRole("alert")).toBeNull();
});

test("switching to the board drops a selection the board cannot act on (list B-08)", async () => {
  await renderBulk({ find_tickets: () => [bulkTicket(1)] });
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  expect(screen.getByText("1 selected")).toBeTruthy();
  act(() => {
    setPreference("ticketLayout", "board");
  });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(10);
  });
  act(() => {
    setPreference("ticketLayout", "list");
  });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(10);
  });
  expect(screen.queryByText("1 selected")).toBeNull();
});

test.each(["ticket", "document", "plan"] as const)(
  "returns to workspace graph filters after opening a %s",
  async (kind) => {
    const openWorkspaceGraph = setupWorkspaceGraph();
    const ticket = bulkTicket(1);
    await renderBulk({
      find_tickets: () => [ticket],
      show_ticket: () => ticket,
      workspace_graph: () => ({
        node_tags: {},
        total: 1,
        nodes: [
          {
            id: "1",
            kind,
            label: "T-KQ1 · First",
            ticket_reference: kind === "ticket" ? "T-KQ1" : null,
            state: "Todo",
            trashed: false,
            activity_detail: false,
          },
        ],
        edges: [],
        next_cursor: null,
        omitted: false,
        omitted_groups: [],
      }),
    });
    await openWorkspaceGraph();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    fireEvent.click(screen.getByRole("radio", { name: "List" }));
    fireEvent.click(screen.getByRole("button", { name: "Filter" }));
    fireEvent.change(screen.getByLabelText("Search"), {
      target: { value: "First" },
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    fireEvent.click(
      screen.getAllByRole("button", { name: "T-KQ1 · First" }).at(-1)!,
    );
    fireEvent.click(
      screen.getByRole("button", { name: /^Open (T-KQ1|Document|Plan)$/ }),
    );
    const back = screen.getByRole("button", {
      name: "Back to workspace graph",
    });
    // Shell SH-14: a ReturnCrumb in the leading slot, not a strip over both panes.
    expect(
      back.closest('[data-slot="pane-header"], .shell-row'),
    ).not.toBeNull();
    fireEvent.click(back);
    if (!screen.queryByLabelText("Search"))
      fireEvent.click(screen.getByRole("button", { name: "Filter" }));
    expect((screen.getByLabelText("Search") as HTMLInputElement).value).toBe(
      "First",
    );
  },
);

test("a sidebar view leaves an open workspace graph", async () => {
  const openWorkspaceGraph = setupWorkspaceGraph();
  const ticket = bulkTicket(1);
  await renderBulk({
    find_tickets: () => [ticket],
    show_ticket: () => ticket,
    workspace_graph: () => ({
      node_tags: {},
      total: 0,
      nodes: [],
      edges: [],
      next_cursor: null,
      omitted: false,
      omitted_groups: [],
    }),
  });
  await openWorkspaceGraph();
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.getByRole("region", { name: "Workspace graph" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "All tickets" }));
  expect(screen.queryByRole("region", { name: "Workspace graph" })).toBeNull();
  expect(screen.queryByText("Back to workspace graph")).toBeNull();
});

test("the sidebar collapses to named icons, expands again, and remembers the choice", async () => {
  const ticket = bulkTicket(1);
  const handlers = { find_tickets: () => [ticket], show_ticket: () => ticket };
  await renderBulk(handlers);
  fireEvent.click(screen.getByRole("button", { name: "Collapse sidebar" }));
  expect(screen.getByRole("button", { name: "Expand sidebar" })).toBeTruthy();
  for (const name of ["Documents", "Trash", "Settings"])
    expect(screen.getByRole("button", { name })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Workspace graph" })).toBeNull();
  expect(screen.getByRole("button", { name: "New ticket" })).toBeTruthy();
  cleanup();
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(screen.getByRole("button", { name: "Expand sidebar" }));
  expect(screen.getByRole("button", { name: "Collapse sidebar" })).toBeTruthy();
});

test("Ctrl+B belongs to the editors and never toggles the sidebar", async () => {
  const ticket = bulkTicket(1);
  await renderBulk({ find_tickets: () => [ticket], show_ticket: () => ticket });
  fireEvent.keyDown(window, { key: "b", ctrlKey: true });
  fireEvent.keyDown(window, { key: "b", metaKey: true });
  expect(screen.getByRole("button", { name: "Collapse sidebar" })).toBeTruthy();
});

test("a failed save of the sidebar state says so and leaves the sidebar as it was", async () => {
  const ticket = bulkTicket(1);
  await renderBulk({ find_tickets: () => [ticket], show_ticket: () => ticket });
  const setItem = vi
    .spyOn(Storage.prototype, "setItem")
    .mockImplementation(() => {
      throw new Error("quota");
    });
  fireEvent.click(screen.getByRole("button", { name: "Collapse sidebar" }));
  setItem.mockRestore();
  expect(screen.getByRole("alert").textContent).toContain(
    "Couldn't save the sidebar state",
  );
  expect(screen.getByRole("button", { name: "Collapse sidebar" })).toBeTruthy();
});

test("a narrow window keeps the sheet and offers no collapse button", async () => {
  viewportState.narrowViewport = true;
  await renderBulk({});
  expect(screen.queryByRole("button", { name: "Collapse sidebar" })).toBeNull();
});

test("opening the workspace graph from Plans does not stack the Plans list", async () => {
  const openWorkspaceGraph = setupWorkspaceGraph();
  const ticket = bulkTicket(1);
  await renderBulk({
    find_tickets: () => [ticket],
    show_ticket: () => ticket,
    workspace_graph: () => ({
      node_tags: {},
      total: 0,
      nodes: [],
      edges: [],
      next_cursor: null,
      omitted: false,
      omitted_groups: [],
    }),
  });
  fireEvent.click(screen.getByRole("button", { name: "Plans" }));
  expect(screen.getByRole("heading", { name: "Plans" })).toBeTruthy();
  await openWorkspaceGraph();
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.getByRole("region", { name: "Workspace graph" })).toBeTruthy();
  expect(screen.queryByRole("heading", { name: "Plans" })).toBeNull();
});

test("returns to local graph state after opening an item", async () => {
  const openWorkspaceGraph = setupWorkspaceGraph();
  const ticket = bulkTicket(1);
  const node = {
    id: "1",
    kind: "ticket",
    label: "T-KQ1 · First",
    ticket_reference: "T-KQ1",
    state: "Todo",
    trashed: false,
    activity_detail: false,
  };
  await renderBulk({
    find_tickets: () => [ticket],
    show_ticket: () => ticket,
    workspace_graph: () => ({
      node_tags: {},
      total: 1,
      nodes: [node],
      edges: [],
      connection_counts: { "1": 1 },
      next_cursor: null,
      omitted: false,
      omitted_groups: [],
    }),
    context_graph_expanded: () => ({
      center: "1",
      nodes: [node],
      edges: [],
      omitted: false,
      omitted_groups: [],
      continuations: [],
      hidden_details: false,
      max_nodes: 100,
      max_edges: 300,
      max_work: 1000,
    }),
  });
  await openWorkspaceGraph();
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(screen.getByRole("radio", { name: "List" }));
  fireEvent.click(
    screen.getAllByRole("button", { name: "T-KQ1 · First" }).at(-1)!,
  );
  fireEvent.click(screen.getByRole("button", { name: "Focus on this item" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(
    screen.getByRole("switch", { name: "Include update details" }),
  );
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(screen.getByRole("button", { name: "Open T-KQ1" }));
  fireEvent.click(screen.getByRole("button", { name: "Back to graph" }));
  expect(
    screen
      .getByRole("switch", { name: "Include update details" })
      .getAttribute("aria-checked"),
  ).toBe("true");
});

test("opens Capture from anywhere with the global shortcut", async () => {
  bridge.invoke.mockImplementation(async (command: string) =>
    bridgeDefault(command),
  );
  render(<App />);
  await screen.findByRole("link", { name: "Skip to content" });
  fireEvent.keyDown(window, { key: "N", shiftKey: true, ctrlKey: true });
  expect(await screen.findByRole("dialog")).toBeTruthy();
});

test("the ticket detail bounds one document scroller and keeps properties in the document", async () => {
  vi.useFakeTimers();
  const ticket = {
    id: "1",
    reference: "T-KQ1",
    title: "First",
    body: "Body fetched on open.",
    status: "Todo",
    trashed: false,
    tags: [],
    project_id: null,
    plan_id: null,
    availability: "Ready",
    prerequisites: [],
    parent: null,
    children: [],
  };
  const open = deferred<typeof ticket>();
  bridge.invoke.mockImplementation(async (command: string) => {
    if (command === "find_tickets") return [ticket];
    if (command === "show_ticket") return open.promise;
    return command === "count_tickets" ? bridgeDefault(command) : [];
  });
  const { container } = render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(bridge.invoke).not.toHaveBeenCalledWith(
    "show_ticket",
    expect.objectContaining({ reference: ticket.reference }),
  );
  fireEvent.click(screen.getByRole("button", { name: /First/ }));
  const panel = container
    .querySelector<HTMLElement>(".ticket-detail")!
    .closest<HTMLElement>(".main-object-workspace")!.parentElement!;
  // The panel clips; if it scrolled, its child would have no bounded height.
  expect(panel.style.overflow).toBe("clip");
  expect(panel.style.display).toBe("flex");
  const detail = panel.querySelector<HTMLElement>(".ticket-detail")!;
  const bounded = detail.querySelectorAll(".detail-scroll");
  expect(bounded).toHaveLength(1);
  expect(bounded[0]!.parentElement).toBe(detail);
  // The context line shares the document's scroller.
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(bridge.invoke).toHaveBeenCalledWith(
    "show_ticket",
    expect.objectContaining({ reference: ticket.reference }),
  );
  expect(screen.queryByText(ticket.body)).toBeNull();
  await act(async () => {
    open.resolve(ticket);
    await vi.advanceTimersByTimeAsync(0);
  });
  const content = bounded[0]!.querySelector<HTMLElement>(".detail-content")!;
  const reading = content.querySelector<HTMLElement>(
    ":scope > .detail-document",
  )!;
  expect(within(reading).getByText(ticket.body)).toBeTruthy();
  expect(content.querySelector(":scope > .ticket-properties")).toBeNull();
  expect(
    within(reading).getByRole("group", { name: "Ticket properties" }),
  ).toBeTruthy();
});

test("the folded sidebar opens Projects and Plans as one menu each", async () => {
  const ticket = bulkTicket(1);
  await renderBulk({ find_tickets: () => [ticket], show_ticket: () => ticket });
  await foldSidebar();
  // The rail holds one entry per group, not a row per project or Plan.
  expect(screen.queryByRole("button", { name: "All projects" })).toBeNull();
  await openManageMenu("Projects", "All projects");
  expect(screen.getByRole("heading", { name: "Projects" })).toBeTruthy();
  await openManageMenu("Plans", "All Plans");
  expect(screen.getByRole("heading", { name: "Plans" })).toBeTruthy();
});

test("every icon on the folded rail names itself in a tooltip", async () => {
  const ticket = bulkTicket(1);
  await renderBulk({ find_tickets: () => [ticket], show_ticket: () => ticket });
  await foldSidebar();
  const rail = document.querySelector<HTMLElement>(".sidebar")!;
  const unnamed = within(rail)
    .getAllByRole("button")
    .filter((button) => {
      // Shell SH-07: Files had no tooltip on the folded rail.
      fireEvent.keyDown(document.body, { key: "Tab" });
      act(() => button.focus());
      const shown = screen
        .queryAllByRole("tooltip")
        .some((tip) => tip.textContent?.trim());
      act(() => button.blur());
      return !shown;
    })
    .map((button) => button.getAttribute("aria-label") ?? button.textContent);
  expect(unnamed).toEqual([]);
  const artifacts = within(rail).getByRole("button", { name: "Artifacts" });
  fireEvent.keyDown(document.body, { key: "Tab" });
  act(() => artifacts.focus());
  expect(screen.getByRole("tooltip", { name: "Artifacts" })).toBeTruthy();
});

// An empty Inbox, so a visit there shows no Retry of its own.
const emptyInbox = {
  inbox_attention: () => ({ entries: [], reviews: [], reminders: [] }),
  chat_list_attention: () => ({ active: [], archived: [] }),
};

test("switching projects after visiting Inbox drops the earlier project's bulk selection and failure alert", async () => {
  const projectA = { id: "pa", name: "Alpha", path: "/a", paths: ["/a"] };
  const projectB = { id: "pb", name: "Beta", path: "/b", paths: ["/b"] };
  const ticketA = bulkTicket(1, { project_id: "pa", title: "Alpha task" });
  const ticketB = bulkTicket(2, { project_id: "pb", title: "Beta task" });
  await renderBulk({
    ...emptyInbox,
    list_projects: () => [projectA, projectB],
    find_tickets: (args: { filter?: { project?: string | null } }) =>
      args.filter?.project === "pb" ? [ticketB] : [ticketA],
    bulk_status: () => {
      throw { code: "unavailable", message: "offline" };
    },
  });

  fireEvent.click(screen.getByRole("button", { name: "Alpha" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.getByText("Alpha task")).toBeTruthy();
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  expect(screen.getByText("1 selected")).toBeTruthy();

  openMenu("Status of selected tickets");
  fireEvent.click(screen.getByRole("menuitem", { name: "Done" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: /Inbox/ }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.queryByText("1 selected")).toBeNull();
  expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();

  fireEvent.click(screen.getByRole("button", { name: "Beta" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.getByText("Beta task")).toBeTruthy();
  expect(screen.queryByText("1 selected")).toBeNull();
  expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
  expect(screen.queryByRole("region", { name: "Bulk edit" })).toBeNull();
});

test("a row still shown from the last scope cannot join the next scope's selection", async () => {
  const projectA = { id: "pa", name: "Alpha", path: "/a", paths: ["/a"] };
  const projectB = { id: "pb", name: "Beta", path: "/b", paths: ["/b"] };
  const ticketA = bulkTicket(1, { project_id: "pa", title: "Alpha task" });
  const ticketB = bulkTicket(2, { project_id: "pb", title: "Beta task" });
  let answerBeta = () => {};
  await renderBulk({
    list_projects: () => [projectA, projectB],
    find_tickets: (args: { filter?: { project?: string | null } }) =>
      args.filter?.project === "pb"
        ? new Promise((resolve) => {
            answerBeta = () => resolve([ticketB]);
          })
        : [ticketA],
  });
  fireEvent.click(screen.getByRole("button", { name: "Alpha" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });

  // Beta's rows are not back yet, so Alpha's stay listed for the loading delay.
  fireEvent.click(screen.getByRole("button", { name: "Beta" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  const kept = screen.getByRole("checkbox", { name: "Select T-KQ1" });
  expect((kept as HTMLInputElement).disabled).toBe(true);
  // Space and Mod+A on the kept row select nothing either.
  const row = screen.getByRole("button", { name: /T-KQ1.*Alpha task/ });
  fireEvent.keyDown(row, { key: " " });
  fireEvent.keyDown(row, { key: "a", metaKey: true });

  await act(async () => {
    answerBeta();
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.getByText("Beta task")).toBeTruthy();
  expect(screen.queryByText(/selected/)).toBeNull();
});

test("a late Select all matching response does not land after changing scope", async () => {
  const projectA = { id: "pa", name: "Alpha", path: "/a", paths: ["/a"] };
  const projectB = { id: "pb", name: "Beta", path: "/b", paths: ["/b"] };
  const alphaTickets = matchingTickets(() => ({ project_id: "pa" }));
  const betaTicket = bulkTicket(99, { project_id: "pb", title: "Beta item" });
  let deferAlphaReads = false;
  const pendingAlphaReads: Array<() => void> = [];
  const alphaOffsetsRead: number[] = [];

  await renderBulk({
    list_projects: () => [projectA, projectB],
    find_tickets: (args: {
      filter?: { project?: string | null; offset?: number };
      references?: string[];
    }) => {
      if (args.references) return alphaTickets;
      if (args.filter?.project === "pb") return [betaTicket];
      const offset = args.filter?.offset ?? 0;
      const page = alphaTickets.slice(offset, offset + 50);
      if (args.filter?.project === "pa") alphaOffsetsRead.push(offset);
      if (deferAlphaReads && args.filter?.project === "pa") {
        return new Promise((resolve) => {
          pendingAlphaReads.push(() => resolve(page));
        });
      }
      return page;
    },
    count_tickets: (args?: { filter?: { project?: string | null } }) =>
      args?.filter?.project === "pb"
        ? counted({ todo: 1 })
        : counted({ todo: 51 }),
  });

  fireEvent.click(screen.getByRole("button", { name: "Alpha" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  openMenu("More selected ticket actions");
  fireEvent.click(screen.getByRole("menuitem", { name: "Select all 50" }));
  deferAlphaReads = true;
  openMenu("More selected ticket actions");
  fireEvent.click(
    screen.getByRole("menuitem", { name: "Select all 51 matching" }),
  );
  expect(pendingAlphaReads.length).toBeGreaterThan(0);

  // Switch scope before Alpha's matching read resolves.
  fireEvent.click(screen.getByRole("button", { name: "Beta" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.getByText("Beta item")).toBeTruthy();
  expect(screen.queryByText(/selected/)).toBeNull();

  // Alpha's matching read now answers in full: its deferred first page, then
  // the second page it reads after it.
  deferAlphaReads = false;
  await act(async () => {
    while (pendingAlphaReads.length > 0) pendingAlphaReads.shift()?.();
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(alphaOffsetsRead).toContain(50);
  expect(screen.queryByText(/selected/)).toBeNull();
  expect(screen.queryByRole("region", { name: "Bulk edit" })).toBeNull();
});

test("a late Select all matching response does not clobber manual toggles, failed bulk edits, or Retry", async () => {
  const all = matchingTickets();
  let deferMatching = false;
  const pendingReads: Array<() => void> = [];
  let failBulk = true;
  const applied: string[][] = [];

  await renderBulk({
    find_tickets: (args: {
      filter?: { offset?: number };
      references?: string[];
    }) => {
      if (args.references) return all;
      const offset = args.filter?.offset ?? 0;
      const page = all.slice(offset, offset + 50);
      if (deferMatching) {
        return new Promise((resolve) => {
          pendingReads.push(() => resolve(page));
        });
      }
      return page;
    },
    count_tickets: () => counted({ todo: 51 }),
    bulk_status: (args: { references: string[] }) => {
      applied.push(args.references);
      if (failBulk) throw { code: "unavailable", message: "offline" };
      return [];
    },
  });

  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  openMenu("More selected ticket actions");
  fireEvent.click(screen.getByRole("menuitem", { name: "Select all 50" }));
  deferMatching = true;
  openMenu("More selected ticket actions");
  fireEvent.click(
    screen.getByRole("menuitem", { name: "Select all 51 matching" }),
  );
  expect(pendingReads.length).toBeGreaterThan(0);

  // Toggling a ticket while Select all matching is in flight invalidates the late answer.
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  expect(screen.getByText("49 selected")).toBeTruthy();
  await act(async () => {
    while (pendingReads.length > 0) pendingReads.shift()?.();
    await Promise.resolve();
  });
  expect(screen.getByText("49 selected")).toBeTruthy();

  // Re-select all 50 visible tickets, start another matching read, submit a failing bulk change, then resolve the late read.
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  expect(screen.getByText("50 selected")).toBeTruthy();
  openMenu("More selected ticket actions");
  fireEvent.click(
    screen.getByRole("menuitem", { name: "Select all 51 matching" }),
  );
  expect(pendingReads.length).toBeGreaterThan(0);
  openMenu("Status of selected tickets");
  fireEvent.click(screen.getByRole("menuitem", { name: "Done" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy();

  await act(async () => {
    while (pendingReads.length > 0) pendingReads.shift()?.();
    await Promise.resolve();
  });
  // Neither the selection count (50) nor lastChange (Retry) was cleared by the late answer.
  expect(screen.getByText("50 selected")).toBeTruthy();
  failBulk = false;
  deferMatching = false;
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(applied).toHaveLength(2);
  expect(applied[1]).toHaveLength(50);
});

test("leaving to Inbox drops an in-flight Select all matching read even after returning", async () => {
  const all = matchingTickets();
  let deferMatching = false;
  const pendingReads: Array<() => void> = [];

  await renderBulk({
    ...emptyInbox,
    find_tickets: (args: {
      filter?: { offset?: number };
      references?: string[];
    }) => {
      if (args.references) return all;
      const offset = args.filter?.offset ?? 0;
      const page = all.slice(offset, offset + 50);
      if (deferMatching) {
        return new Promise((resolve) => {
          pendingReads.push(() => resolve(page));
        });
      }
      return page;
    },
    count_tickets: () => counted({ todo: 51 }),
  });

  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  openMenu("More selected ticket actions");
  fireEvent.click(screen.getByRole("menuitem", { name: "Select all 50" }));
  deferMatching = true;
  openMenu("More selected ticket actions");
  fireEvent.click(
    screen.getByRole("menuitem", { name: "Select all 51 matching" }),
  );
  expect(pendingReads.length).toBeGreaterThan(0);

  fireEvent.click(screen.getByRole("button", { name: /^Inbox/ }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  deferMatching = false;
  fireEvent.click(screen.getByRole("button", { name: "All tickets" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.getByText("50 selected")).toBeTruthy();

  await act(async () => {
    while (pendingReads.length > 0) pendingReads.shift()?.();
    await Promise.resolve();
  });
  expect(screen.getByText("50 selected")).toBeTruthy();
});
