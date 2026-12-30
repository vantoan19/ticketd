import { revealFailureDetails } from "@/test/failure-details";
// @vitest-environment jsdom

import {
  act,
  cleanup,
  fireEvent,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { renderWithReads as render } from "@/test/render-with-reads";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import { preloadAllLazyViews } from "@/app/lazy-view";
import { invoke } from "@tauri-apps/api/core";
import { hostFailure, syncStatus } from "@/features/sync/sync-fixtures";
import { SyncStatusContext } from "@/features/sync/sync-status";
import {
  syncReview,
  type ConflictSummary,
  type Notice,
} from "@/lib/sync-review-api";
import { Inbox } from "@/features/tickets/Inbox";
import type { PlaceStore } from "@/app/navigation";
import { chatSummarySchema } from "@/features/chats/client";
import { InboxTriageProvider } from "@/features/tickets/InboxTriageProvider";
import {
  triageId,
  useInboxTriage,
} from "@/features/tickets/inbox-triage-context";
import { deferred } from "@/lib/workspace-reads/test-support";

beforeAll(async () => {
  await preloadAllLazyViews();
});

const hours = (n: number) => new Date(Date.now() - n * 3600000).toISOString();

let ordinary: unknown[] = [];
vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async (command: string) =>
    command === "inbox_attention"
      ? { entries: ordinary, reviews: [], reminders: [] }
      : command === "inbox"
        ? ordinary
        : undefined,
  ),
}));
vi.mock("@/lib/sync-review-api", () => ({
  syncReview: {
    conflicts: vi.fn(),
    notices: vi.fn(),
    setRead: vi.fn(),
    conflict: vi.fn(() => new Promise(() => {})),
    resolve: vi.fn(),
  },
}));

const conflict: ConflictSummary = {
  kind: "ticket",
  id: "guid-12",
  reference: "T-KQ12",
  title: "Rate-limit failed login attempts",
  fields: ["status", "body"],
  detected_at: hours(1),
  read: false,
};
const notices: Notice[] = [
  {
    kind: "dependency_removed",
    id: "notice-1",
    timestamp: hours(0.5),
    read: false,
    reference: "T-MW10",
    title: "Add a login audit log",
    relation: "blocks",
    other: "T-MW9",
  },
  {
    kind: "unreadable_file",
    id: "notice-2",
    timestamp: hours(2),
    read: true,
    path: "tickets/T-MW21.md",
    reason: "unknown field 'priority' in a ticket",
  },
];

const select = vi.fn();
const open = () =>
  render(<Inbox revision={0} select={select} onBrowse={vi.fn()} />);
const entryOf = (text: string | RegExp) => {
  const item = screen.getByText(text).closest("li");
  if (!item) throw new Error("not an Inbox entry");
  return within(item);
};

beforeEach(() => {
  ordinary = [];
  vi.mocked(syncReview.conflicts).mockResolvedValue([conflict]);
  vi.mocked(syncReview.notices).mockResolvedValue(notices);
  vi.mocked(syncReview.setRead).mockResolvedValue();
});
afterEach(() => {
  cleanup();
  vi.clearAllMocks();
  vi.unstubAllGlobals();
});

test("a conflict is an Inbox entry that opens the comparison", async () => {
  open();
  const summary = await screen.findByText(
    "Needs review · Status and Description changed on two desktops",
  );
  expect(entryOf(/^Needs review/).getByText("T-KQ12")).toBeTruthy();
  fireEvent.click(summary);
  expect(screen.getByRole("dialog", { name: "Review changes" })).toBeTruthy();
  expect(select).not.toHaveBeenCalled();
  expect(syncReview.setRead).toHaveBeenCalledWith(["guid-12"], true);
});

test("more than three conflicts share a group that opens the rest and reviews all", async () => {
  vi.mocked(syncReview.conflicts).mockResolvedValue(
    [1, 2, 3, 4].map((n) => ({
      ...conflict,
      id: `guid-${n}`,
      title: `Record ${n}`,
      detected_at: hours(n),
    })),
  );
  open();
  const group = within(
    await screen.findByRole("region", {
      name: /Changed on two computers/,
    }),
  );
  expect(group.getAllByRole("listitem")).toHaveLength(3);
  fireEvent.click(group.getByRole("button", { name: "Show 1 more" }));
  expect(group.getAllByRole("listitem")).toHaveLength(4);
  fireEvent.click(group.getByRole("button", { name: "Review all…" }));
  expect(screen.getByRole("dialog", { name: "Review changes" })).toBeTruthy();
});

test.each([
  { outcome: "removes its row when no fields remain", newField: false },
  {
    outcome: "keeps its row when a new conflicting field arrives",
    newField: true,
  },
])("resolving a conflict $outcome", async ({ newField }) => {
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  const other = {
    ...conflict,
    id: "guid-13",
    reference: "T-KQ13",
    title: "Review the audit log",
  };
  const arriving = {
    ...conflict,
    id: "guid-14",
    reference: "T-KQ14",
    title: "Review the new retention setting",
  };
  let conflicts = [{ ...conflict, fields: ["body"] }, other];
  vi.mocked(syncReview.conflicts).mockImplementation(async () => conflicts);
  vi.mocked(syncReview.conflict).mockResolvedValueOnce({
    ...conflict,
    local_device: "Laptop",
    fields: [
      {
        field: "body",
        section: null,
        local: "Keep five attempts.",
        remote: "Keep ten attempts.",
        local_changed_at: hours(2),
        remote_changed_at: hours(2),
        remote_device: "Desktop",
        detected_at: conflict.detected_at,
      },
    ],
  });
  vi.mocked(syncReview.resolve).mockImplementationOnce(async () => {
    conflicts = newField
      ? [{ ...conflict, fields: ["status"] }, other, arriving]
      : [other, arriving];
  });
  render(
    <InboxTriageProvider active>
      <Inbox revision={0} select={select} onBrowse={vi.fn()} />
    </InboxTriageProvider>,
  );
  const row = await screen.findByRole("button", {
    name: /Rate-limit failed login attempts.*Needs review/,
  });
  await screen.findByText(other.title);
  act(() => row.focus());
  fireEvent.click(row);
  const dialog = screen.getByRole("dialog", { name: "Review changes" });
  await within(dialog).findByRole("radio", {
    name: "Description from this desktop",
  });
  if (newField) conflicts = [conflict, other, arriving];
  fireEvent.click(
    within(dialog).getByRole("button", { name: "Save and next" }),
  );

  // The next record opens in the same dialog.
  await within(dialog).findByText(new RegExp(other.title));
  fireEvent.click(within(dialog).getByRole("button", { name: "Later" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  if (newField) {
    expect(
      entryOf(conflict.title).getByText(
        "Needs review · Status changed on two desktops",
      ),
    ).toBeTruthy();
  } else {
    expect(screen.queryByText(conflict.title)).toBeNull();
  }
  expect(screen.getByText(other.title)).toBeTruthy();
  expect(screen.queryByText(arriving.title)).toBeNull();
  expect(select).not.toHaveBeenCalled();
});

test("an unread conflict is not announced as all caught up, a read one is", async () => {
  vi.mocked(syncReview.notices).mockResolvedValue([]);
  open();
  await screen.findByText(/^Needs review/);
  expect(screen.queryByText("You're all caught up")).toBeNull();
  cleanup();
  vi.mocked(syncReview.conflicts).mockResolvedValue([
    { ...conflict, read: true },
  ]);
  open();
  expect(await screen.findByText("You're all caught up")).toBeTruthy();
});

test("notices need no decision: a removed dependency opens its ticket, an unreadable file only reads", async () => {
  open();
  fireEvent.click(
    await screen.findByText(
      "Sync removed “blocks T-MW9” · it would have made a loop",
    ),
  );
  expect(select).toHaveBeenCalledWith("T-MW10");
  expect(syncReview.setRead).toHaveBeenCalledWith(["notice-1"], true);
  const file = entryOf("A Drive file could not be read");
  expect(
    file.getByText(
      "tickets/T-MW21.md was skipped · unknown field 'priority' in a ticket",
    ),
  ).toBeTruthy();
  expect(screen.queryByRole("dialog")).toBeNull();
  // Nothing to open: the row does not act on a click, nor look clickable.
  fireEvent.click(file.getByText(/^tickets\/T-MW21\.md was skipped/));
  expect(select).toHaveBeenCalledTimes(1);
  expect(syncReview.setRead).toHaveBeenCalledTimes(1);
  const row = screen
    .getByText("A Drive file could not be read")
    .closest(".inbox-entry");
  expect(row?.hasAttribute("data-static")).toBe(true);
  // It still takes focus, so E marks it.
  expect(document.activeElement).toBe(row?.querySelector(".inbox-ticket"));
  // Its summary names a path, so it wraps rather than being cut off.
  expect(row?.hasAttribute("data-wrap")).toBe(true);
  // Already read, so its action marks it unread.
  fireEvent.click(file.getByRole("button", { name: /Mark .* unread/ }));
  expect(syncReview.setRead).toHaveBeenCalledWith(["notice-2"], false);
});

test("a Drive file notice opens the Ticket it belongs to when that Ticket is here", async () => {
  vi.mocked(syncReview.conflicts).mockResolvedValue([]);
  vi.mocked(syncReview.notices).mockResolvedValue([
    {
      kind: "unreadable_file",
      id: "notice-4",
      timestamp: hours(1),
      read: false,
      path: "tickets/T-MW21 Fix login.md",
      reason: "unknown field 'priority' in a ticket",
      ticket_reference: "T-MW21",
    },
  ]);
  open();
  await screen.findByText("A Drive file could not be read");
  const file = entryOf("A Drive file could not be read");
  expect(file.getByText("T-MW21")).toBeTruthy();
  fireEvent.click(file.getByText(/was skipped/));
  expect(select).toHaveBeenCalledWith("T-MW21");
  expect(syncReview.setRead).toHaveBeenCalledWith(["notice-4"], true);
  const row = screen
    .getByText("A Drive file could not be read")
    .closest(".inbox-entry");
  expect(row?.hasAttribute("data-static")).toBe(false);
});

test("a file notice opened during triage leaves no earlier entry's card or Chat above its Ticket", async () => {
  ordinary = [
    {
      id: 1,
      reference: "T-KQ12",
      title: "Ordinary",
      kind: "status",
      from_value: "Todo",
      to_value: "Done",
      timestamp: hours(0.5),
      read: true,
      editing_agent: null,
    },
  ];
  vi.mocked(syncReview.conflicts).mockResolvedValue([]);
  vi.mocked(syncReview.notices).mockResolvedValue([
    {
      kind: "unreadable_file",
      id: "notice-4",
      timestamp: hours(1),
      read: true,
      path: "tickets/T-MW21 Fix login.md",
      reason: "unknown field 'priority' in a ticket",
      ticket_reference: "T-MW21",
    },
  ]);
  const now = new Date().toISOString();
  const waitingChat = chatSummarySchema.parse({
    id: "chat-1",
    title: "Run checks",
    harness_id: "codex",
    harness_name: "codex",
    retention: "active",
    activity: "waiting",
    needs_you: true,
    created_at: now,
    updated_at: now,
    status: { rank: "approval", unseen: true, word: "Approval needed" },
    muted: false,
  });
  // The triage card and the Chat beside the Inbox are drawn from these.
  function Triage() {
    const triage = useInboxTriage();
    return (
      <>
        <output aria-label="Triage selection">
          {triage?.selection ? triageId(triage.selection) : "none"}
        </output>
        <output aria-label="Triage Chat">{triage?.chatId ?? "none"}</output>
        <button
          type="button"
          onClick={() => triage?.choose({ kind: "chat", chat: waitingChat })}
        >
          Open its Chat
        </button>
      </>
    );
  }
  let saved: unknown;
  const places: PlaceStore = {
    recall: (() => saved) as PlaceStore["recall"],
    remember: (_destination, _key, value) => {
      saved = value;
    },
    forget: () => {
      saved = undefined;
    },
  };
  const view = () => (
    <InboxTriageProvider
      active
      onDismiss={() => places.forget("inbox", "inbox")}
    >
      <Inbox revision={0} select={select} onBrowse={vi.fn()} places={places} />
      <Triage />
    </InboxTriageProvider>
  );
  const opened = render(view());
  fireEvent.click(await screen.findByText("Ordinary"));
  expect(screen.getByLabelText("Triage selection").textContent).toBe("entry:1");
  fireEvent.click(screen.getByRole("button", { name: "Open its Chat" }));
  expect(screen.getByLabelText("Triage selection").textContent).toBe(
    "chat:chat-1",
  );
  expect(screen.getByLabelText("Triage Chat").textContent).toBe("chat-1");
  fireEvent.click(await screen.findByText(/was skipped/));
  expect(select).toHaveBeenLastCalledWith("T-MW21");
  expect(screen.getByLabelText("Triage selection").textContent).toBe("none");
  expect(screen.getByLabelText("Triage Chat").textContent).toBe("none");

  opened.unmount();
  render(view());
  await screen.findByText("Ordinary");
  await act(async () => {});
  expect(screen.getByLabelText("Triage selection").textContent).toBe("none");
});

test("a replaced file and a record too large to sync are worded as what they are", async () => {
  const file = { id: "n", timestamp: hours(1), path: "tickets/T-MW21.md" };
  vi.mocked(syncReview.notices).mockResolvedValue([
    {
      ...file,
      kind: "replaced_file",
      read: true,
      reason: "unknown field 'priority' in a ticket",
    },
    {
      ...file,
      id: "m",
      kind: "oversized_record",
      read: false,
      reason: "larger than 8 MiB, the most a record's file may be",
    },
  ]);
  open();
  await screen.findByText("A Drive file was replaced");
  expect(
    entryOf("A Drive file was replaced").getByText(
      "tickets/T-MW21.md could not be read and was replaced by this desktop's version · unknown field 'priority' in a ticket · the earlier file is in Drive's version history",
    ),
  ).toBeTruthy();
  expect(
    entryOf("A record is too large to sync").getByText(
      "tickets/T-MW21.md was not uploaded · larger than 8 MiB, the most a record's file may be · shorten it to sync it",
    ),
  ).toBeTruthy();
});

test("conflicts need action above time-ordered updates and mark only shown unread entries", async () => {
  ordinary = [
    {
      id: 1,
      reference: "T-KQ1",
      title: "Ordinary",
      kind: "status",
      from_value: "Todo",
      to_value: "Done",
      timestamp: hours(0.75),
      read: false,
      editing_agent: null,
    },
  ];
  open();
  await screen.findByText(/^Needs review/);
  const titles = screen
    .getAllByRole("listitem")
    .map((item) => item.querySelector(".inbox-title")?.textContent);
  expect(titles).toEqual([
    "Rate-limit failed login attempts",
    "Add a login audit log",
    "Ordinary",
    "A Drive file could not be read",
  ]);
  expect(screen.getByText(/^Needs review/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Mark all read" }));
  await waitFor(() =>
    expect(syncReview.setRead).toHaveBeenCalledWith(
      ["notice-1", "guid-12"],
      true,
    ),
  );
});

test("a removed parent link is a notice naming the parent", async () => {
  vi.mocked(syncReview.conflicts).mockResolvedValue([]);
  vi.mocked(syncReview.notices).mockResolvedValue([
    {
      kind: "parent_removed",
      id: "notice-3",
      timestamp: hours(1),
      read: false,
      reference: "T-MW10",
      title: "Add a login audit log",
      other: "T-KQ4",
    },
  ]);
  open();
  expect(
    await screen.findByText(
      "Sync removed parent T-KQ4 · it would have made a loop",
    ),
  ).toBeTruthy();
});

test("a failed mark as read says what the host reported", async () => {
  const real = (
    await vi.importActual<typeof import("@/lib/sync-review-api")>(
      "@/lib/sync-review-api",
    )
  ).syncReview;
  vi.mocked(syncReview.setRead).mockImplementation(real.setRead);
  vi.mocked(invoke).mockImplementation((command: string) =>
    command === "set_sync_read"
      ? Promise.reject(hostFailure("the Workspace is busy"))
      : Promise.resolve(
          command === "inbox_attention"
            ? { entries: ordinary, reviews: [], reminders: [] }
            : command === "inbox"
              ? ordinary
              : undefined,
        ),
  );
  open();
  await screen.findByText(/^Needs review/);
  fireEvent.click(
    entryOf("A Drive file could not be read").getByRole("button", {
      name: /Mark .* unread/,
    }),
  );
  await revealFailureDetails();
  expect(screen.getByText(/the Workspace is busy/)).toBeTruthy();
});

test("file notices of an S3 binding name the object and the bucket, not Drive", async () => {
  vi.mocked(syncReview.conflicts).mockResolvedValue([]);
  vi.mocked(syncReview.notices).mockResolvedValue([
    {
      kind: "unreadable_file",
      id: "notice-5",
      timestamp: hours(1),
      read: false,
      path: "tickets/T-MW21.md",
      reason: "unknown field 'priority' in a ticket",
    },
    {
      kind: "replaced_file",
      id: "notice-6",
      timestamp: hours(2),
      read: false,
      path: "tickets/T-MW22.md",
      reason: "unknown field 'priority' in a ticket",
    },
  ]);
  render(
    <SyncStatusContext
      value={{
        status: syncStatus({ provider: "s3" }),
        apply: () => {},
        refresh: () => Promise.reject(new Error("unused")),
        openSettings: () => {},
        openReview: () => {},
      }}
    >
      <Inbox revision={0} select={select} onBrowse={vi.fn()} />
    </SyncStatusContext>,
  );
  await screen.findByText("An S3 object could not be read");
  expect(
    entryOf("An S3 object was replaced").getByText(
      /the earlier object is in the bucket's version history/,
    ),
  ).toBeTruthy();
  expect(document.body.textContent).not.toMatch(/drive/i);
});

test("the Inbox shows its empty state only after both initial sync review reads settle", async () => {
  const conflicts = deferred<ConflictSummary[]>();
  const noticesDeferred = deferred<Notice[]>();
  const settledMessage = "You're all caught up";
  vi.mocked(syncReview.conflicts).mockReturnValue(conflicts.promise);
  vi.mocked(syncReview.notices).mockReturnValue(noticesDeferred.promise);

  open();
  await act(async () => {});
  expect(screen.queryByText(settledMessage)).toBeNull();

  await act(async () => {
    conflicts.resolve([]);
  });
  expect(screen.queryByText(settledMessage)).toBeNull();

  await act(async () => {
    noticesDeferred.resolve([]);
  });
  expect(await screen.findByText("You're all caught up")).toBeTruthy();
});

test("failed initial sync review read shows failure with Retry, never caught up, and recovers on Retry", async () => {
  vi.mocked(syncReview.conflicts).mockRejectedValueOnce(
    new Error("sync offline"),
  );
  vi.mocked(syncReview.notices).mockResolvedValueOnce([]);

  open();
  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toContain("load sync review");
  expect(screen.queryByText("You're all caught up")).toBeNull();

  vi.mocked(syncReview.conflicts).mockResolvedValueOnce([conflict]);
  vi.mocked(syncReview.notices).mockResolvedValueOnce([]);
  fireEvent.click(within(alert).getByRole("button", { name: "Retry" }));
  expect(
    await screen.findByText("Rate-limit failed login attempts"),
  ).toBeTruthy();
});

test("failed sync review refresh keeps previously loaded entries with Retry and never shows caught up", async () => {
  vi.mocked(syncReview.conflicts).mockResolvedValueOnce([conflict]);
  vi.mocked(syncReview.notices).mockResolvedValueOnce([]);

  const { rerender } = open();
  expect(
    await screen.findByText("Rate-limit failed login attempts"),
  ).toBeTruthy();

  vi.mocked(syncReview.conflicts).mockRejectedValueOnce(new Error("sync busy"));
  vi.mocked(syncReview.notices).mockResolvedValueOnce([]);
  rerender(<Inbox revision={1} select={select} onBrowse={vi.fn()} />);

  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toContain("load sync review");
  expect(screen.getByText("Rate-limit failed login attempts")).toBeTruthy();
  expect(screen.queryByText("You're all caught up")).toBeNull();
});
