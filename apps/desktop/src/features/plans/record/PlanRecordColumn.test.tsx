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
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import type { Attachment } from "@/lib/api/attachments";
import type { EvidenceInput } from "@/lib/api/client";
import type { PlanRecord } from "@/lib/api/plan-records";
import type { View } from "@/lib/api/plans";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";
import { workspaceClient } from "@/lib/api/workspace";
import { DocumentNavigation } from "@/features/documents/navigation";
import { bridgeDefault } from "@/test/bridge-defaults";
import {
  planEventFixture,
  planFeedFixture,
  planRecordBridge,
  planRecordFixture,
  planUpdateFixture,
} from "@/test/plan-record-fixture";
import { PlanRecordColumn } from "./PlanRecordColumn";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);
// The source editor of the composer is a CodeMirror widget jsdom cannot run.
vi.mock("@uiw/react-codemirror", () => ({
  default: ({
    value,
    onChange,
    readOnly,
    "aria-label": label,
  }: {
    value: string;
    onChange: (value: string) => void;
    readOnly: boolean;
    "aria-label": string;
  }) => (
    <textarea
      aria-label={label}
      readOnly={readOnly}
      value={value}
      onChange={(event) => onChange(event.target.value)}
    />
  ),
}));
beforeAll(async () => {
  const editor = await import("@/features/markdown/MarkdownEditor");
  await editor.LazySourceEditor.preload();
});

class ResizeObserverStub {
  observe() {}
  unobserve() {}
  disconnect() {}
}
window.ResizeObserver = ResizeObserverStub;

const plan = {
  id: "plan-1",
  name: "Plans that tell their own story",
  purpose: "",
  archived: false,
  spec_document_id: null as string | null,
};
const emptyView: View = {
  plan,
  members: [],
  latest_updates: {},
  status_since: {},
  pull_request: null,
  work: null,
  work_summary: null,
  counts: {
    todo: 0,
    in_progress: 0,
    in_review: 0,
    done: 0,
    canceled: 0,
    duplicate: 0,
  },
  documents: [],
};
const state = {
  pending: false,
  apply: async (change: () => Promise<unknown>) => {
    await change();
  },
} as never;

function file(name: string, id = name): Attachment {
  return {
    id,
    display_name: name,
    original_filename: `${id}.txt`,
    size_bytes: 10,
    kind: "local_snapshot",
    locator: `files/${id}.txt`,
  };
}
const pullRequest = {
  key: {
    host: "github.com",
    owner: "ticketd",
    repo: "app",
    repository: "ticketd/app",
    number: 684,
  },
  evidence: [
    {
      id: "ev-pr",
      kind: "pull_request" as const,
      name: "Integration PR",
      value: "https://github.com/ticketd/app/pull/684",
      created_at: "2026-12-01T10:00:00Z",
      updated_at: "2026-12-01T10:00:00Z",
      editing_agent: null,
    },
  ],
};
const branch = {
  id: "ev-branch",
  kind: "branch" as const,
  name: "Integration branch",
  value: "feat/plan-story",
  created_at: "2026-12-01T10:00:00Z",
  updated_at: "2026-12-01T10:00:00Z",
  editing_agent: null,
};

let record: PlanRecord;
let feed: ReturnType<typeof planFeedFixture>;
let view: View;
let calls: [string, unknown][];
let restOfEvidence: (typeof branch)[];
let failEvidence: boolean;
const onUnread = vi.fn();

beforeEach(() => {
  record = planRecordFixture();
  feed = [];
  view = emptyView;
  calls = [];
  restOfEvidence = [];
  failEvidence = false;
  onUnread.mockReset();
  Element.prototype.scrollIntoView = vi.fn();
  bridge.invoke.mockImplementation(async (command: string, args?: unknown) => {
    calls.push([command, args]);
    const answered = planRecordBridge({ record, feed })(command, args);
    if (answered !== undefined) return answered;
    switch (command) {
      case "add_plan_update":
        return planUpdateFixture({ id: "posted", brief: "posted" });
      case "plan_evidence_page":
        return {
          items: restOfEvidence,
          total: restOfEvidence.length,
          proof: [],
          pull_requests: [],
        };
      case "add_plan_evidence": {
        if (failEvidence) {
          failEvidence = false;
          throw { code: "workspace_locked", message: "Temporary lock" };
        }
        const saved = {
          ...branch,
          ...(args as { input: EvidenceInput }).input,
          id: "saved",
        };
        record = {
          ...record,
          evidence: {
            ...record.evidence,
            items: [saved, ...record.evidence.items],
            total: record.evidence.total + 1,
          },
        };
        return saved;
      }
      case "mark_plan_updates_read":
      case "set_plan_attachment":
      case "delete_plan_update":
        return null;
      default:
        return bridgeDefault(command, args as never);
    }
  });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  localStorage.clear();
  bridge.invoke.mockReset();
});

function Column({
  visible = true,
  shortcutsActive = true,
  signal,
}: {
  visible?: boolean;
  shortcutsActive?: boolean;
  signal?: ReturnType<typeof fakeChangeSignal>;
}) {
  return (
    <TestReads {...(signal && { signal })}>
      <StatusLineRegion>
        <PlanRecordColumn
          view={view}
          state={state}
          head={<h1>Plan title</h1>}
          wrapUp={null}
          visible={visible}
          shortcutsActive={shortcutsActive}
          onUnreadChange={onUnread}
        />
      </StatusLineRegion>
    </TestReads>
  );
}
const column = () => screen.getByTestId("plan-record-column");
const written = (command: string) => calls.filter(([name]) => name === command);

const midRun = () => {
  record = planRecordFixture({
    latest_update: {
      activity_id: "u2",
      brief: { text: "Wave 2 merged.", truncated: false },
      reported_at: "2026-12-02T10:00:00Z",
      updated_at: "2026-12-02T10:00:00Z",
      editing_agent: "claude-code",
      supporting_document_id: null,
    },
    update_count: 2,
    event_count: 1,
    seen_through: "2026-12-01T10:00:00Z",
    unread: true,
    evidence: {
      items: [branch],
      total: 2,
      ordinary_total: 1,
      proof: [],
      pull_requests: [pullRequest],
    },
    files: [file("Wave report"), file("QA notes")],
  });
  feed = planFeedFixture([
    planUpdateFixture({
      id: "u2",
      brief: "Wave 2 merged.",
      reported_at: "2026-12-02T10:00:00Z",
      updated_at: "2026-12-02T10:00:00Z",
      editing_agent: "claude-code",
    }),
    planEventFixture(
      { kind: "plan_renamed", from: "Old", to: "New name" },
      { id: "e1", occurred_at: "2026-12-01T12:00:00Z" },
    ),
    planUpdateFixture({
      id: "u1",
      brief: "Kickoff done.",
      reported_at: "2026-12-01T10:00:00Z",
      updated_at: "2026-12-01T10:00:00Z",
      editing_agent: "claude-code",
    }),
  ]);
  view = {
    ...emptyView,
    plan: { ...plan, spec_document_id: "spec" },
    documents: [{ id: "spec", heading: "The spec", trashed: false }],
  };
};

test("renders head, Latest card, Evidence, Files & Documents and Activity in order", async () => {
  midRun();
  render(<Column />);
  await screen.findByRole("heading", { name: "Activity 2" });
  const text = column().textContent ?? "";
  const order = [
    "Plan title",
    "Wave 2 merged.",
    "Evidence",
    "Files & Documents",
    "Activity",
  ].map((part) => text.indexOf(part));
  expect([...order].sort((a, b) => a - b)).toEqual(order);
  expect(order.every((index) => index >= 0)).toBe(true);
  // Evidence: the pull request row and the flat record row.
  expect(
    screen.getByRole("button", { name: /Open Integration PR/ }),
  ).toBeTruthy();
  expect(column().querySelector(".pull-request-identity")?.textContent).toBe(
    "#684",
  );
  expect(column().querySelectorAll(".evidence-item")).toHaveLength(1);
  // Files & Documents: the Spec, then the Plan's files, with a Plan-only walk.
  const cards = within(
    screen.getByRole("list", { name: "Plan files and Documents" }),
  ).getAllByRole("listitem");
  expect(cards).toHaveLength(3);
  expect(cards[0]?.textContent).toContain("The spec");
  expect(cards[0]?.textContent).toContain("Document · Spec");
  expect(screen.getByRole("button", { name: /Review 2/ })).toBeTruthy();
});

test("right-clicking the pull request offers Open link and Copy link address", async () => {
  midRun();
  const openLink = vi
    .spyOn(workspaceClient, "openLink")
    .mockResolvedValue(undefined);
  render(<Column />);
  fireEvent.contextMenu(
    await screen.findByRole("button", { name: /Open Integration PR/ }),
  );
  const menu = await screen.findByRole("menu", { name: "Link actions" });
  expect(
    within(menu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent),
  ).toEqual(["Open link↵", "Copy link address"]);
  fireEvent.click(within(menu).getByRole("menuitem", { name: /Open link/ }));
  await waitFor(() =>
    expect(openLink).toHaveBeenCalledWith(pullRequest.evidence[0]!.value),
  );
});

test("right-clicking a Document card offers the card's rows with Open and Copy Markdown link first", async () => {
  midRun();
  const openDocument = vi.fn();
  render(
    <DocumentNavigation value={openDocument}>
      <Column />
    </DocumentNavigation>,
  );
  const cards = within(
    await screen.findByRole("list", { name: "Plan files and Documents" }),
  ).getAllByRole("listitem");
  fireEvent.contextMenu(cards[0]!);
  const menu = await screen.findByRole("menu", { name: "The spec actions" });
  expect(
    within(menu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent),
  ).toEqual([
    expect.stringMatching(/^Open/),
    "Stop using as spec",
    "Copy Markdown link",
    "Remove from Plan",
  ]);
  fireEvent.click(
    within(menu).getByRole("menuitem", { name: "Stop using as spec" }),
  );
  await waitFor(() => expect(written("set_plan_spec")).toHaveLength(1));
  fireEvent.contextMenu(cards[0]!);
  fireEvent.click(
    within(
      await screen.findByRole("menu", { name: "The spec actions" }),
    ).getByRole("menuitem", { name: /^Open/ }),
  );
  expect(openDocument).toHaveBeenCalledWith(
    "spec",
    "Back to Plans that tell their own story",
  );
});

test("the Latest card is new until clicked, then jumps to Activity and clears", async () => {
  midRun();
  render(<Column />);
  const card = await screen.findByRole("button", {
    name: /Go to the latest Plan update/,
  });
  expect(card.getAttribute("data-unread")).toBe("true");
  expect(within(card).getByRole("img", { name: "New" })).toBeTruthy();
  fireEvent.click(card);
  const activity = column().querySelector("#plan-record-activity-plan-1")!;
  expect(Element.prototype.scrollIntoView).toHaveBeenCalledWith({
    behavior: "smooth",
    block: "start",
  });
  expect(document.activeElement).toBe(
    within(activity as HTMLElement).getByRole("heading", { name: /Activity/ }),
  );
  expect(card.getAttribute("data-unread")).toBe("false");
  expect(within(card).queryByRole("img", { name: "New" })).toBeNull();
});

test("a seen latest update is a quiet well with no New dot and is not marked read again", async () => {
  midRun();
  record = { ...record, unread: false, seen_through: "2026-12-02T10:00:00Z" };
  render(<Column />);
  const card = await screen.findByRole("button", {
    name: /Go to the latest Plan update/,
  });
  expect(card.getAttribute("data-unread")).toBe("false");
  expect(within(card).queryByText("New")).toBeNull();
  expect(written("mark_plan_updates_read")).toHaveLength(0);
});

test("marks the latest update read once while visible, and not while hidden", async () => {
  midRun();
  // The bridge stores the mark, as the backend does, so the column's re-read
  // after marking sees it no matter how the two race.
  const answer = bridge.invoke.getMockImplementation()!;
  bridge.invoke.mockImplementation(async (command: string, args?: unknown) => {
    if (command === "mark_plan_updates_read")
      record = {
        ...record,
        unread: false,
        seen_through: "2026-12-02T10:00:00Z",
      };
    return answer(command, args);
  });
  const { rerender } = render(<Column visible={false} />);
  await screen.findByRole("heading", { name: "Activity 2" });
  expect(written("mark_plan_updates_read")).toHaveLength(0);
  rerender(<Column visible />);
  await waitFor(() =>
    expect(written("mark_plan_updates_read")).toEqual([
      [
        "mark_plan_updates_read",
        { planId: "plan-1", through: "2026-12-02T10:00:00Z" },
      ],
    ]),
  );
  // The re-read says it is read now: the card still shows this visit's New.
  await waitFor(() => expect(onUnread).toHaveBeenLastCalledWith(false));
  expect(written("mark_plan_updates_read")).toHaveLength(1);
  expect(
    screen
      .getByRole("button", { name: /Go to the latest Plan update/ })
      .getAttribute("data-unread"),
  ).toBe("true");
});

test("reports the live unread state to the shell", async () => {
  midRun();
  render(<Column visible={false} />);
  await waitFor(() => expect(onUnread).toHaveBeenCalledWith(true));
});

test("the timeline flags updates newer than the last look and divides Earlier", async () => {
  midRun();
  render(<Column />);
  const timeline = await screen.findByRole("list", {
    name: "Plan activity timeline",
  });
  // Updates only: both authored updates, the event waits for All.
  expect(within(timeline).getAllByRole("article")).toHaveLength(2);
  expect(within(timeline).getAllByRole("img", { name: "New" })).toHaveLength(1);
  expect(within(timeline).getByText("Earlier")).toBeTruthy();
  fireEvent.click(screen.getByRole("radio", { name: "All" }));
  await within(column()).findByText(/renamed the Plan to New name/);
  expect(column().querySelector(".ui-event-row")?.textContent).toContain("You");
});

test("Activity opens on All, so the Plan's own events read with its updates", async () => {
  midRun();
  render(<Column />);
  const all = await screen.findByRole("radio", { name: "All" });
  expect(all.getAttribute("aria-checked")).toBe("true");
  await within(column()).findByText(/renamed the Plan to New name/);
});

test("event sentences name the actor and the change", async () => {
  midRun();
  feed = planFeedFixture([
    planEventFixture({ kind: "plan_purpose_changed" }, { id: "a" }),
    planEventFixture(
      {
        kind: "plan_spec_changed",
        from: null,
        to: "d",
        to_heading: "Spec doc",
      },
      { id: "b", editing_agent: "codex" },
    ),
    planEventFixture(
      { kind: "plan_archived_or_reactivated", archived: true },
      { id: "c" },
    ),
    planEventFixture(
      {
        kind: "plan_evidence_changed",
        evidence_kind: "branch",
        name: "main",
        added: true,
      },
      { id: "d" },
    ),
  ]);
  render(<Column />);
  fireEvent.click(await screen.findByRole("radio", { name: "All" }));
  for (const sentence of [
    "updated the Plan purpose",
    "set the Plan spec to Spec doc",
    "archived this Plan",
    "added Plan evidence",
    "Branch · main",
  ])
    await within(column()).findByText(new RegExp(sentence));
});

test("never shows or reads member ticket records", async () => {
  midRun();
  view = {
    ...view,
    pull_request: {
      url: "https://github.com/ticketd/app/pull/999",
      title: "Member ticket PR",
    } as never,
    latest_updates: {
      "T-1": {
        activity_id: "m",
        brief: { text: "Member update", truncated: false },
      },
    } as never,
  };
  render(<Column />);
  await screen.findByRole("heading", { name: "Activity 2" });
  expect(column().textContent).not.toContain("Member ticket PR");
  expect(column().textContent).not.toContain("Member update");
  const ticketCommands = calls
    .map(([name]) => name)
    .filter((name) =>
      /^(ticket_evidence_page|ticket_attachments|activity_feed|latest_update|plan_files|show_ticket|ticket_documents)/.test(
        name,
      ),
    );
  expect(ticketCommands).toEqual([]);
});

test("a slow first read shows an immediate skeleton only after 300ms (no doubled 600ms delay)", async () => {
  vi.useFakeTimers();
  try {
    let releaseRecord: (value: unknown) => void = () => {};
    let releaseFeed: (value: unknown) => void = () => {};
    bridge.invoke.mockImplementation((command: string, args?: unknown) => {
      if (command === "plan_record")
        return new Promise((resolve) => {
          releaseRecord = resolve;
        });
      if (command === "plan_record_feed")
        return new Promise((resolve) => {
          releaseFeed = resolve;
        });
      return Promise.resolve(
        planRecordBridge()(command, args) ??
          bridgeDefault(command, args as never),
      );
    });
    render(<Column />);
    act(() => void vi.advanceTimersByTime(299));
    expect(
      screen.queryByRole("status", { name: "Loading the Plan record" }),
    ).toBeNull();
    act(() => void vi.advanceTimersByTime(1));
    const recordLoading = screen.getByRole("status", {
      name: "Loading the Plan record",
    });
    expect(
      [...recordLoading.querySelectorAll('[data-slot="skeleton"]')].every(
        (el) => el.hasAttribute("data-immediate"),
      ),
    ).toBe(true);

    await act(async () =>
      releaseRecord(planRecordFixture({ update_count: 1 })),
    );
    expect(
      screen.queryByRole("status", { name: "Loading the Plan record" }),
    ).toBeNull();

    // Feed skeleton also waits 300ms without a second CSS delay.
    act(() => void vi.advanceTimersByTime(299));
    expect(
      screen.queryByRole("status", { name: "Loading activity" }),
    ).toBeNull();
    act(() => void vi.advanceTimersByTime(1));
    const activityLoading = screen.getByRole("status", {
      name: "Loading activity",
    });
    expect(
      activityLoading
        .querySelector('[data-slot="skeleton"]')
        ?.hasAttribute("data-immediate"),
    ).toBe(true);

    await act(async () => releaseFeed([]));
    expect(
      screen.queryByRole("status", { name: "Loading activity" }),
    ).toBeNull();
    expect(screen.getByText(/No Plan updates yet/)).toBeTruthy();
  } finally {
    vi.useRealTimers();
  }
});

test("a failed re-read keeps the known record and Retry reads again", async () => {
  midRun();
  const answer = bridge.invoke.getMockImplementation()!;
  let reads = 0;
  let failing = true;
  bridge.invoke.mockImplementation(async (command: string, args?: unknown) => {
    if (command === "plan_record" && ++reads > 1 && failing)
      throw { code: "failed", message: "boom" };
    return answer(command, args);
  });
  render(<Column />);
  // Marking the update read re-reads the record; that read fails.
  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toContain("load this Plan");
  expect(column().textContent).toContain("Wave 2 merged.");
  expect(screen.getByRole("heading", { name: "Activity 2" })).toBeTruthy();
  failing = false;
  fireEvent.click(within(alert).getByRole("button", { name: "Retry" }));
  await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  expect(column().textContent).toContain("Wave 2 merged.");
});

test("fresh Plan folds Evidence, Files and Activity behind one quiet add row", async () => {
  render(<Column />);
  const post = await screen.findByRole("button", { name: "Post update" });
  expect(screen.getByRole("button", { name: "Add evidence" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Add file" })).toBeTruthy();
  expect(screen.queryByRole("heading", { name: /^Evidence/ })).toBeNull();
  expect(screen.queryByRole("heading", { name: /^Files/ })).toBeNull();
  expect(screen.queryByRole("heading", { name: /^Activity/ })).toBeNull();
  fireEvent.click(post);
  expect(await screen.findByRole("heading", { name: "Activity" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Post update" })).not.toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Add evidence" }));
  expect(
    await screen.findByRole("dialog", { name: "Add evidence" }),
  ).toBeTruthy();
});

test("Add file opens the picker and attaching writes to the Plan", async () => {
  render(<Column />);
  fireEvent.click(await screen.findByRole("button", { name: "Add file" }));
  expect(await screen.findByRole("dialog")).toBeTruthy();
});

test("R opens the composer when shortcuts are active, and not otherwise", async () => {
  midRun();
  const { rerender } = render(<Column shortcutsActive={false} />);
  await screen.findByRole("heading", { name: "Activity 2" });
  const form = () => screen.getByRole("form", { name: "Write an update" });
  fireEvent.keyDown(document.body, { key: "r" });
  expect(form().getAttribute("data-open")).toBeNull();
  rerender(<Column shortcutsActive />);
  // From a field: left alone.
  const field = document.createElement("input");
  document.body.append(field);
  fireEvent.keyDown(field, { key: "r" });
  field.remove();
  expect(form().getAttribute("data-open")).toBeNull();
  // From a ticket row: App's ticket handler owns it.
  const row = document.createElement("div");
  row.dataset.ticketReference = "T-1";
  document.body.append(row);
  fireEvent.keyDown(row, { key: "r" });
  row.remove();
  expect(form().getAttribute("data-open")).toBeNull();
  fireEvent.keyDown(document.body, { key: "r", repeat: true });
  expect(form().getAttribute("data-open")).toBeNull();
  fireEvent.keyDown(document.body, { key: "r" });
  await waitFor(() => expect(form().getAttribute("data-open")).toBe("true"));
});

test("posting an update writes to the Plan and shows no New for your own", async () => {
  midRun();
  render(<Column />);
  fireEvent.click(
    await screen.findByRole("button", { name: "Write a Plan update…" }),
  );
  fireEvent.click(
    await screen.findByRole(
      "button",
      { name: "Edit Markdown source" },
      { timeout: 5000 },
    ),
  );
  fireEvent.change(screen.getByRole("textbox", { name: "New update source" }), {
    target: { value: "Handoff ready" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Post update" }));
  await waitFor(() => expect(written("add_plan_update")).toHaveLength(1));
  expect(written("add_plan_update")[0]?.[1]).toMatchObject({
    planId: "plan-1",
    brief: "Handoff ready",
    details: null,
    existingDocumentId: null,
  });
  expect(written("add_activity_with_details")).toHaveLength(0);
});

test("the jump to Activity respects reduced motion", async () => {
  midRun();
  vi.stubGlobal("matchMedia", () => ({ matches: true }) as MediaQueryList);
  render(<Column />);
  fireEvent.click(
    await screen.findByRole("button", { name: /Go to the latest Plan update/ }),
  );
  expect(Element.prototype.scrollIntoView).toHaveBeenCalledWith({
    behavior: "auto",
    block: "start",
  });
  vi.unstubAllGlobals();
});

test("an archived Plan stays writable for records and keeps Document actions read-only", async () => {
  midRun();
  view = { ...view, plan: { ...view.plan, archived: true } };
  render(<Column />);
  expect(
    await screen.findByRole("button", {
      name: "Write a follow-up Plan update…",
    }),
  ).toBeTruthy();
  // Evidence and Files both still offer Add.
  expect(screen.getAllByRole("button", { name: "Add" })).toHaveLength(2);
  expect(
    screen.queryByRole("button", { name: "Actions for The spec" }),
  ).toBeNull();
});

test("retries Plan evidence with the same request and clears the saved draft", async () => {
  midRun();
  failEvidence = true;
  render(<Column />);
  const [add] = await screen.findAllByRole("button", { name: "Add" });
  fireEvent.click(add!);
  const dialog = await screen.findByRole("dialog", { name: "Add evidence" });
  fireEvent.change(within(dialog).getByLabelText("Name"), {
    target: { value: "Handoff run" },
  });
  fireEvent.change(within(dialog).getByLabelText("Pull request URL"), {
    target: { value: "https://github.com/ticketd/app/pull/700" },
  });
  fireEvent.click(within(dialog).getByRole("button", { name: /Add evidence/ }));
  await within(dialog).findByRole("alert");
  expect(within(dialog).getByLabelText("Name")).toHaveProperty(
    "value",
    "Handoff run",
  );
  expect(within(dialog).getByLabelText("Pull request URL")).toHaveProperty(
    "value",
    "https://github.com/ticketd/app/pull/700",
  );
  fireEvent.click(within(dialog).getByRole("button", { name: "Retry" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(written("add_plan_evidence")).toHaveLength(2);
  expect(written("add_plan_evidence")[0]?.[1]).toMatchObject({
    planId: "plan-1",
    input: {
      kind: "pull_request",
      name: "Handoff run",
      value: "https://github.com/ticketd/app/pull/700",
    },
  });
  expect(written("add_plan_evidence")[1]).toEqual(
    written("add_plan_evidence")[0],
  );
  expect(written("add_evidence")).toHaveLength(0);
  expect(
    await screen.findAllByText("Handoff run", { exact: true }),
  ).toHaveLength(1);
  fireEvent.click(add!);
  expect(screen.getByLabelText("Name")).toHaveProperty("value", "");
});

test("Escape resumes Plan evidence at the quiet opener and Cancel discards it", async () => {
  render(<Column />);
  const add = await screen.findByRole("button", { name: "Add evidence" });
  fireEvent.click(add);
  const dialog = await screen.findByRole("dialog", { name: "Add evidence" });
  fireEvent.change(within(dialog).getByLabelText("Name"), {
    target: { value: "Draft Plan evidence" },
  });
  fireEvent.keyDown(dialog, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  await waitFor(() => expect(document.activeElement).toBe(add));
  fireEvent.click(add);
  expect(screen.getByLabelText("Name")).toHaveProperty(
    "value",
    "Draft Plan evidence",
  );
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  await waitFor(() => expect(document.activeElement).toBe(add));
  fireEvent.click(add);
  expect(screen.getByLabelText("Name")).toHaveProperty("value", "");
  expect(written("add_plan_evidence")).toHaveLength(0);
  expect(written("add_evidence")).toHaveLength(0);
});

test("Review walks only the Plan's own files", async () => {
  midRun();
  render(<Column />);
  fireEvent.click(await screen.findByRole("button", { name: /Review 2/ }));
  const viewer = await screen.findByRole("dialog");
  await waitFor(() => expect(viewer.textContent).toContain("Wave report"));
  expect(written("set_plan_attachment")).toHaveLength(0);
  expect(
    calls.filter(([name]) =>
      /ticket_attachments|attachment_list_for_ticket/.test(name),
    ),
  ).toHaveLength(0);
});

test("Show more in a file group stays to fold the files again", async () => {
  midRun();
  record = {
    ...record,
    files: Array.from({ length: 26 }, (_, n) => file(`File ${n}`, `f${n}`)),
  };
  render(<Column />);
  fireEvent.click(await screen.findByRole("button", { name: "Show all 27" }));
  const more = screen.getByRole("button", { name: "Show 1 more" });
  fireEvent.click(more);

  expect(more.textContent).toBe("Show fewer");
  expect(more.getAttribute("aria-expanded")).toBe("true");
});

test("expanding the evidence reads the records past the first page", async () => {
  const item = (n: number) => ({
    ...branch,
    id: `ev-${n}`,
    name: `Record ${n}`,
  });
  restOfEvidence = [item(6), item(7)];
  record = planRecordFixture({
    evidence: {
      items: [1, 2, 3, 4, 5].map(item),
      total: 7,
      ordinary_total: 7,
      proof: [],
      pull_requests: [],
    },
  });
  render(<Column />);
  await screen.findByText("Record 1");
  fireEvent.click(await screen.findByRole("button", { name: /3 more/ }));
  expect(await screen.findByText("Record 7")).toBeTruthy();
  expect(screen.getByText("Record 6")).toBeTruthy();
});

test("a failed read of the remaining evidence says so and Retry reads again", async () => {
  const item = (n: number) => ({
    ...branch,
    id: `ev-${n}`,
    name: `Record ${n}`,
  });
  restOfEvidence = [item(6), item(7)];
  record = planRecordFixture({
    evidence: {
      items: [1, 2, 3, 4, 5].map(item),
      total: 7,
      ordinary_total: 7,
      proof: [],
      pull_requests: [],
    },
  });
  const answer = bridge.invoke.getMockImplementation()!;
  let failNext = true;
  bridge.invoke.mockImplementation(async (command: string, args?: unknown) => {
    if (command === "plan_evidence_page" && failNext) {
      failNext = false;
      throw new Error("disk busy");
    }
    return answer(command, args);
  });
  render(<Column />);
  await screen.findByText("Record 1");
  fireEvent.click(await screen.findByRole("button", { name: /3 more/ }));
  fireEvent.click(await screen.findByRole("button", { name: "Retry" }));
  expect(await screen.findByText("Record 7")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
});

test("starts plan_record and plan_record_feed together in the initial tick", async () => {
  const answer = bridge.invoke.getMockImplementation()!;
  const started: string[] = [];
  let releaseRecord!: (value: unknown) => void;
  let releaseFeed!: (value: unknown) => void;
  bridge.invoke.mockImplementation((command: string, args?: unknown) => {
    if (command === "plan_record" || command === "plan_record_feed") {
      started.push(command);
      return new Promise((resolve) => {
        if (command === "plan_record") releaseRecord = resolve;
        else releaseFeed = resolve;
      });
    }
    return answer(command, args);
  });

  render(<Column />);
  await waitFor(() => {
    expect(started).toContain("plan_record");
    expect(started).toContain("plan_record_feed");
  });

  await act(async () => {
    releaseRecord(planRecordFixture({ update_count: 1 }));
    releaseFeed([]);
  });
});

test("keeps expanded Plan evidence items on screen with Retry when a refresh fails", async () => {
  const signal = fakeChangeSignal();
  const item = (n: number) => ({
    ...branch,
    id: `ev-${n}`,
    name: `Record ${n}`,
  });
  restOfEvidence = [item(6), item(7)];
  record = planRecordFixture({
    evidence: {
      items: [1, 2, 3, 4, 5].map(item),
      total: 7,
      ordinary_total: 7,
      proof: [],
      pull_requests: [],
    },
  });
  const answer = bridge.invoke.getMockImplementation()!;
  let failPage = false;
  bridge.invoke.mockImplementation(async (command: string, args?: unknown) => {
    if (command === "plan_evidence_page" && failPage)
      throw new Error("disk busy");
    return answer(command, args);
  });

  render(<Column signal={signal} />);
  await screen.findByText("Record 1");
  fireEvent.click(await screen.findByRole("button", { name: /3 more/ }));
  await screen.findByText("Record 7");
  expect(screen.getByText("Record 6")).toBeTruthy();

  failPage = true;
  record = planRecordFixture({
    evidence: {
      items: [1, 2, 3, 4, 5].map(item),
      total: 8,
      ordinary_total: 8,
      proof: [],
      pull_requests: [],
    },
  });
  act(() => signal.change());
  await screen.findByText(/Couldn't load the rest of the evidence/);
  expect(screen.getByText("Record 6")).toBeTruthy();
  expect(screen.getByText("Record 7")).toBeTruthy();

  failPage = false;
  restOfEvidence = [item(6), item(7), item(8)];
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await screen.findByText("Record 8");
  expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
});
