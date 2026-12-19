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
import {
  afterEach,
  beforeAll,
  beforeEach,
  describe,
  expect,
  test,
  vi,
} from "vitest";
import type { ComponentProps } from "react";
import type { ChangeSignal } from "@/lib/workspace-reads";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { deferred } from "@/lib/workspace-reads/test-support";
import { Activity as ActivitySection } from "./Activity";
import { OpenTicketFor } from "./open-ticket/parts/activity-testing";
import { ticketFor } from "./open-ticket/parts/ticket-fixture";
import { DocumentNavigation } from "@/features/documents/navigation";
import {
  DraftRecoveryContext,
  type DraftRecovery,
} from "@/lib/draft-recovery-context";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
// The Document picker's list (cmdk) scrolls the highlighted row into view.
Element.prototype.scrollIntoView ??= () => {};
vi.mock("@tauri-apps/api/core", () => bridge);
// Source entry exercises the real controlled editor; jsdom lacks the native
// selection and layout APIs used by the external CodeMirror widget.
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
// The source editor loads lazily. Load it once up front so no test waits on
// the import, which is slow when many test files start together.
beforeAll(async () => {
  const editor = await import("@/features/markdown/MarkdownEditor");
  await editor.LazySourceEditor.preload();
});
afterEach(() => {
  vi.useRealTimers();
  cleanup();
  bridge.invoke.mockReset();
  localStorage.clear();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

/** Activity as a section of the open Ticket, as on the page. */
function Activity({
  signal,
  hidden,
  ...props
}: ComponentProps<typeof ActivitySection> & {
  signal?: ChangeSignal;
  hidden?: boolean;
}) {
  return (
    <OpenTicketFor
      reference={props.reference}
      {...(signal && { signal })}
      {...(hidden !== undefined && { hidden })}
    >
      <ActivitySection {...props} />
    </OpenTicketFor>
  );
}

test("preserves a note draft on a failed save and prevents repeated submissions", async () => {
  let rejectSave: (reason: Error) => void = () => {};
  bridge.invoke.mockImplementation((command: string) => {
    if (command === "ticket_history" || command === "activity_feed")
      return Promise.resolve([]);
    return new Promise((_resolve, reject) => {
      rejectSave = reject;
    });
  });
  render(<Activity reference="T-KQ1" projects={[]} active trashed={false} />);
  fireEvent.click(screen.getByRole("button", { name: "Write an update…" }));
  fireEvent.click(
    await screen.findByRole(
      "button",
      { name: "Edit Markdown source" },
      { timeout: 5000 },
    ),
  );
  const composer = screen.getByRole("textbox", { name: "New update source" });
  fireEvent.change(composer, { target: { value: "A **draft**" } });
  fireEvent.click(screen.getByRole("button", { name: "Post update" }));
  expect(
    screen.getByRole("button", { name: "Saving…" }).hasAttribute("disabled"),
  ).toBe(true);
  expect(composer).toHaveProperty("readOnly", true);
  fireEvent.submit(
    screen.getByRole("button", { name: "Saving…" }).closest("form")!,
  );
  await waitFor(() =>
    expect(bridge.invoke).toHaveBeenCalledWith(
      "add_activity_with_details",
      expect.anything(),
    ),
  );
  rejectSave(new Error("Database busy"));
  await waitFor(() =>
    expect(screen.getByRole("alert").textContent).toContain(
      "The result couldn't be confirmed",
    ),
  );
  expect(composer).toHaveProperty("value", "A **draft**");
  expect(
    JSON.parse(localStorage.getItem("ticketd:activity-draft:T-KQ1") ?? "{}"),
  ).toMatchObject({ brief: "A **draft**" });
  expect(composer).toHaveProperty("readOnly", false);
  expect(
    bridge.invoke.mock.calls.filter(
      ([command]) => command === "add_activity_with_details",
    ),
  ).toHaveLength(1);
});

test("opens the selected note even when it is outside the loaded page", async () => {
  bridge.invoke.mockImplementation((command: string) => {
    if (command === "get_activity")
      return Promise.resolve({
        id: "older",
        ticket_id: "ticket-1",
        brief: "Edited finding",
        reported_at: "2026-01-01",
        updated_at: "2026-01-02",
        editing_agent: null,
      });
    if (command === "ticket_history" || command === "activity_feed")
      return Promise.resolve([]);
    throw new Error(`Unexpected command: ${command}`);
  });
  render(
    <Activity
      reference="T-KQ1"
      projects={[]}
      active
      trashed={false}
      target={{ id: "older", key: 1 }}
    />,
  );
  const note = await screen.findByLabelText("Selected update");
  expect(note.textContent).toContain("Edited finding");
  expect(note.closest("ol")).not.toBeNull();
  expect(
    screen.getByRole("button", { name: /Actions for update from/ }),
  ).toBeTruthy();
  // Revealing a note also moves focus to it, so the keyboard lands there.
  expect(document.activeElement).toBe(note);
});

test("reveals the existing chronological note without scrolling the workspace", async () => {
  const selected = {
    id: "selected",
    ticket_id: "ticket-1",
    brief: "A single update",
    reported_at: "2026-01-01T00:00:00Z",
    updated_at: "2026-01-01T00:00:00Z",
    editing_agent: null,
  };
  bridge.invoke.mockImplementation(async (command: string) => {
    if (command === "get_activity") return selected;
    if (command === "activity_feed")
      return [{ type: "authored", activity: selected }];
    if (command === "ticket_history") return [];
    throw new Error(`Unexpected command: ${command}`);
  });
  const workspace = document.createElement("div");
  const scroller = document.createElement("div");
  workspace.scrollTop = 17;
  scroller.className = "detail-scroll";
  workspace.append(scroller);
  document.body.append(workspace);
  Object.defineProperty(scroller, "clientHeight", { value: 300 });
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(
    function (this: HTMLElement) {
      if (this === scroller) return new DOMRect(0, 100, 500, 300);
      if (this.getAttribute("aria-label") === "Selected update")
        return new DOMRect(0, 500, 500, 100);
      return new DOMRect();
    },
  );
  render(
    <Activity
      reference="T-KQ1"
      projects={[]}
      active
      trashed={false}
      latestNoteId="selected"
      target={{ id: "selected", key: 1 }}
    />,
    { container: scroller },
  );
  const note = await screen.findByLabelText("Selected update");
  await waitFor(() =>
    expect(screen.getAllByText("A single update")).toHaveLength(1),
  );
  expect(note.closest("ol")).not.toBeNull();
  expect(document.activeElement).toBe(note);
  expect(scroller.scrollTop).toBe(300);
  expect(workspace.scrollTop).toBe(17);
  workspace.remove();
});

test("does not duplicate an unloaded target when its page is later loaded", async () => {
  const selected = {
    id: "older",
    ticket_id: "ticket-1",
    brief: "Earlier update",
    reported_at: "2026-01-01T00:00:00Z",
    updated_at: "2026-01-01T00:00:00Z",
    editing_agent: null,
  };
  const firstPage = Array.from({ length: 50 }, (_, index) => ({
    ...selected,
    id: `recent-${index}`,
    brief: `Recent update ${index}`,
    reported_at: "2026-10-01T00:00:00Z",
    updated_at: "2026-10-01T00:00:00Z",
  }));
  bridge.invoke.mockImplementation(
    async (command: string, args?: { offset: number }) => {
      if (command === "get_activity") return selected;
      if (command === "activity_update_count") return 51;
      if (command === "activity_feed")
        return (args?.offset ? [selected] : firstPage).map((activity) => ({
          type: "authored",
          activity,
        }));
      if (command === "ticket_history") return [];
      throw new Error(`Unexpected command: ${command}`);
    },
  );
  render(
    <Activity
      reference="T-KQ1"
      projects={[]}
      active
      trashed={false}
      target={{ id: "older", key: 1 }}
    />,
  );
  const timeline = await screen.findByRole("list", {
    name: "Activity timeline",
  });
  await within(timeline).findByLabelText("Selected update");
  fireEvent.click(
    await screen.findByRole("button", { name: "Show 48 earlier updates" }),
  );
  await waitFor(() =>
    expect(bridge.invoke).toHaveBeenCalledWith("activity_feed", {
      reference: "T-KQ1",
      limit: 50,
      offset: 50,
      updatesOnly: true,
    }),
  );
  await waitFor(() =>
    expect(screen.getAllByText("Earlier update")).toHaveLength(1),
  );
});

test("an unloaded targeted note can be edited and deleted without a stale copy", async () => {
  let saved: {
    id: string;
    ticket_id: string;
    brief: string;
    reported_at: string;
    updated_at: string;
    editing_agent: string | null;
  } | null = {
    id: "older",
    ticket_id: "ticket-1",
    brief: "Earlier update",
    reported_at: "2026-01-01T00:00:00Z",
    updated_at: "2026-01-01T00:00:00Z",
    editing_agent: null,
  };
  bridge.invoke.mockImplementation(
    async (command: string, args?: { patch: { brief: string } }) => {
      if (command === "get_activity") return saved;
      if (command === "activity_feed" || command === "ticket_history")
        return [];
      if (command === "edit_activity" && saved) {
        saved = { ...saved, brief: args!.patch.brief };
        return saved;
      }
      if (command === "delete_activity") {
        saved = null;
        return;
      }
      throw new Error(`Unexpected command: ${command}`);
    },
  );
  const targetProps = {
    reference: "T-KQ1",
    projects: [],
    active: true,
    trashed: false,
    target: { id: "older", key: 1 },
  };
  const signal = fakeChangeSignal();
  render(<Activity {...targetProps} signal={signal} />);
  await screen.findByText("Earlier update");
  fireEvent.pointerDown(
    screen.getByRole("button", { name: /Actions for update from/ }),
    { button: 0, ctrlKey: false },
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: "Edit update" }));
  expect(screen.queryByText(/The saved update changed/)).toBeNull();
  fireEvent.click(
    await within(screen.getByRole("form", { name: "Edit update" })).findByRole(
      "button",
      { name: "Edit Markdown source" },
    ),
  );
  fireEvent.change(
    screen.getByRole("textbox", { name: "Edit update source" }),
    {
      target: { value: "Edited earlier update" },
    },
  );
  saved = { ...saved!, brief: "Changed externally" };
  await act(async () => signal.change());
  await screen.findByText(/The saved update changed/);
  expect(
    screen.getByRole("textbox", { name: "Edit update source" }),
  ).toHaveProperty("value", "Edited earlier update");
  fireEvent.click(screen.getByRole("button", { name: "Save update" }));
  await screen.findByText("Edited earlier update");
  expect(screen.queryByText("Earlier update")).toBeNull();
  fireEvent.pointerDown(
    screen.getByRole("button", { name: /Actions for update from/ }),
    { button: 0, ctrlKey: false },
  );
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Delete update…" }),
  );
  fireEvent.click(await screen.findByRole("button", { name: "Delete update" }));
  await waitFor(() =>
    expect(screen.queryByText("Edited earlier update")).toBeNull(),
  );
});

test("finishing a note edit does not discard a newer note navigation", async () => {
  const first = {
    id: "first",
    ticket_id: "ticket-1",
    brief: "First target",
    reported_at: "2026-01-01T00:00:00Z",
    updated_at: "2026-01-01T00:00:00Z",
    editing_agent: null,
  };
  const second = { ...first, id: "second", brief: "Second target" };
  let finishSave: (note: typeof first) => void = () => {};
  let finishSecond: (note: typeof first) => void = () => {};
  const save = new Promise<typeof first>((resolve) => (finishSave = resolve));
  const secondRead = new Promise<typeof first>(
    (resolve) => (finishSecond = resolve),
  );
  bridge.invoke.mockImplementation(
    async (command: string, args?: { id: string }) => {
      if (command === "get_activity")
        return args?.id === "second" ? secondRead : first;
      if (command === "activity_feed" || command === "ticket_history")
        return [];
      if (command === "edit_activity") return save;
      throw new Error(`Unexpected command: ${command}`);
    },
  );
  const targetProps = {
    reference: "T-KQ1",
    projects: [],
    active: true,
    trashed: false,
  };
  const view = render(
    <Activity {...targetProps} target={{ id: "first", key: 1 }} />,
  );
  await screen.findByText("First target");
  fireEvent.pointerDown(
    screen.getByRole("button", { name: /Actions for update from/ }),
    { button: 0, ctrlKey: false },
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: "Edit update" }));
  fireEvent.click(screen.getByRole("button", { name: "Save update" }));
  view.rerender(
    <Activity {...targetProps} target={{ id: "second", key: 2 }} />,
  );
  await waitFor(() =>
    expect(bridge.invoke).toHaveBeenCalledWith("get_activity", {
      reference: "T-KQ1",
      id: "second",
    }),
  );
  await act(async () => finishSave({ ...first, brief: "Saved first" }));
  // The save reports the change, which reads the update now asked for too.
  await act(async () => finishSecond(second));
  await waitFor(() => expect(screen.queryByText("Saving…")).toBeNull());
  expect(await screen.findByText("Second target")).toBeTruthy();
  expect(screen.queryByText("Saved first")).toBeNull();
});

const props = {
  reference: "T-KQ1",
  projects: [],
  active: true,
  trashed: false,
};
const original = {
  id: "note-1",
  ticket_id: "ticket-1",
  brief: "Original **note**",
  reported_at: "2026-10-31T10:00:00Z",
  updated_at: "2026-10-31T10:00:00Z",
  editing_agent: "cli-agent",
};

test("rejects blank notes and adds canonical Markdown only on explicit submission", async () => {
  const scoped = { ...props, reference: "T-KQ10" };
  let saved: (typeof original)[] = [];
  bridge.invoke.mockImplementation(
    async (command: string, args?: { brief: string }) => {
      if (command === "activity_feed")
        return saved.map((activity) => ({ type: "authored", activity }));
      if (command === "ticket_history") return [];
      if (command === "add_activity_with_details") {
        const note = { ...original, brief: args!.brief };
        saved = [note];
        return note;
      }
      throw new Error(`Unexpected ${command}`);
    },
  );
  render(<Activity {...scoped} />);
  expect(screen.queryByRole("textbox")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Write an update…" }));
  const add = screen.getByRole("button", { name: "Post update" });
  expect(add).toHaveProperty("disabled", true);
  fireEvent.submit(add.closest("form")!);
  fireEvent.click(
    await screen.findByRole("button", { name: "Edit Markdown source" }),
  );
  const source = screen.getByRole("textbox", { name: "New update source" });
  fireEvent.change(source, { target: { value: " \n\t" } });
  fireEvent.submit(add.closest("form")!);
  expect(
    bridge.invoke.mock.calls.filter(
      ([command]) => command === "add_activity_with_details",
    ),
  ).toHaveLength(0);
  fireEvent.change(source, { target: { value: "## Finding\n\n- [x] Done" } });
  fireEvent.click(screen.getByRole("button", { name: "Use rich editor" }));
  expect(
    screen.getByRole("textbox", { name: "New update rich text" }).textContent,
  ).toContain("Finding");
  // Inserting a file or switching modes never posts.
  fireEvent.click(screen.getByRole("button", { name: "Edit Markdown source" }));
  fireEvent.click(screen.getByRole("button", { name: "Use rich editor" }));
  expect(
    bridge.invoke.mock.calls.filter(
      ([command]) => command === "add_activity_with_details",
    ),
  ).toHaveLength(0);
  fireEvent.click(add);
  await waitFor(() =>
    expect(screen.getByRole("heading", { name: "Finding" })).toBeTruthy(),
  );
  expect(saved[0]?.brief).toBe("## Finding\n\n- [x] Done");
  await waitFor(() => expect(screen.queryByRole("textbox")).toBeNull());
  expect(screen.getByRole("button", { name: "Write an update…" })).toBeTruthy();
});

test("preserves new and edited drafts across hidden navigation, external refresh and failed edits, then cancels back to the new draft", async () => {
  const scoped = { ...props, reference: "T-KQ11" };
  let saved = { ...original };
  bridge.invoke.mockImplementation(async (command: string) => {
    if (command === "activity_feed")
      return [{ type: "authored", activity: saved }];
    if (command === "ticket_history") return [];
    if (command === "edit_activity") throw new Error("Disk full");
    throw new Error(`Unexpected ${command}`);
  });
  const signal = fakeChangeSignal();
  const view = render(<Activity {...scoped} signal={signal} />);
  await screen.findByText("cli-agent");
  fireEvent.click(screen.getByRole("button", { name: "Write an update…" }));
  fireEvent.click(
    await screen.findByRole("button", { name: "Edit Markdown source" }),
  );
  fireEvent.change(screen.getByRole("textbox", { name: "New update source" }), {
    target: { value: "Unsubmitted new draft" },
  });
  fireEvent.pointerDown(
    screen.getByRole("button", { name: /Actions for update from/ }),
    { button: 0, ctrlKey: false },
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: "Edit update" }));
  expect(
    screen.getByRole("textbox", { name: "Edit update rich text" }).textContent,
  ).toContain("Original note");
  fireEvent.click(
    await within(screen.getByRole("form", { name: "Edit update" })).findByRole(
      "button",
      { name: "Edit Markdown source" },
    ),
  );
  fireEvent.change(
    screen.getByRole("textbox", { name: "Edit update source" }),
    {
      target: { value: "My edited **draft**" },
    },
  );
  view.rerender(<Activity {...scoped} signal={signal} hidden active={false} />);
  saved = { ...saved, brief: "An external update" };
  await act(async () => signal.change());
  view.rerender(<Activity {...scoped} signal={signal} />);
  await screen.findByText(/The saved update changed while you were editing/);
  expect(
    screen.getByRole("textbox", { name: "Edit update source" }),
  ).toHaveProperty("value", "My edited **draft**");
  fireEvent.click(screen.getByRole("button", { name: "Save update" }));
  await waitFor(() =>
    expect(screen.getByRole("alert").textContent).toContain(
      "The result couldn't be confirmed",
    ),
  );
  expect(
    screen.getByRole("textbox", { name: "Edit update source" }),
  ).toHaveProperty("value", "My edited **draft**");
  fireEvent.click(screen.getByRole("button", { name: "Cancel edit" }));
  // The composer was never replaced: it still holds the new draft.
  expect(
    screen.getByRole("textbox", { name: "New update source" }),
  ).toHaveProperty("value", "Unsubmitted new draft");
  view.rerender(<Activity {...scoped} signal={signal} trashed />);
  expect(screen.queryByRole("textbox")).toBeNull();
  expect(screen.queryByRole("button", { name: "Post update" })).toBeNull();
});

test("explicitly saves an edited note and returns to the untouched new draft", async () => {
  const scoped = { ...props, reference: "T-KQ12" };
  let saved = { ...original };
  bridge.invoke.mockImplementation(
    async (command: string, args?: { patch: { brief: string } }) => {
      if (command === "activity_feed")
        return [{ type: "authored", activity: saved }];
      if (command === "ticket_history") return [];
      if (command === "edit_activity") {
        saved = { ...saved, brief: args!.patch.brief };
        return saved;
      }
      throw new Error(`Unexpected ${command}`);
    },
  );
  render(<Activity {...scoped} />);
  await screen.findByText("cli-agent");
  fireEvent.pointerDown(
    screen.getByRole("button", { name: /Actions for update from/ }),
    { button: 0, ctrlKey: false },
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: "Edit update" }));
  fireEvent.click(
    await within(screen.getByRole("form", { name: "Edit update" })).findByRole(
      "button",
      { name: "Edit Markdown source" },
    ),
  );
  fireEvent.change(
    screen.getByRole("textbox", { name: "Edit update source" }),
    {
      target: { value: "## Edited finding" },
    },
  );
  fireEvent.click(screen.getByRole("button", { name: "Save update" }));
  await screen.findByRole("heading", { name: "Edited finding" });
  expect(saved.brief).toBe("## Edited finding");
  expect(screen.getByRole("button", { name: "Write an update…" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Cancel edit" })).toBeNull();
});

test("recovers an unpublished brief after the desktop restarts", async () => {
  localStorage.setItem(
    "ticketd:activity-draft:T-KQ987",
    "A recovered **brief**",
  );
  bridge.invoke.mockResolvedValue([]);
  render(<Activity reference="T-KQ987" projects={[]} active trashed={false} />);
  fireEvent.click(
    await screen.findByRole("button", { name: "Edit Markdown source" }),
  );
  expect(
    screen.getByRole("textbox", { name: "New update source" }),
  ).toHaveProperty("value", "A recovered **brief**");
  expect(
    bridge.invoke.mock.calls.some(
      ([command]) => command === "add_activity_with_details",
    ),
  ).toBe(false);
  localStorage.removeItem("ticketd:activity-draft:T-KQ987");
});

test("reports when a brief cannot be saved locally", async () => {
  bridge.invoke.mockResolvedValue([]);
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("Storage unavailable");
  });
  render(<Activity {...props} reference="T-KQ988" />);
  fireEvent.click(screen.getByRole("button", { name: "Write an update…" }));
  fireEvent.click(
    await screen.findByRole("button", { name: "Edit Markdown source" }),
  );
  fireEvent.change(screen.getByRole("textbox", { name: "New update source" }), {
    target: { value: "Still in the editor" },
  });
  expect(screen.getByRole("alert").textContent).toContain(
    "Couldn't save the unpublished update",
  );
  expect(
    screen.getByRole("textbox", { name: "New update source" }),
  ).toHaveProperty("value", "Still in the editor");
});

test("restores unpublished details after remount", async () => {
  bridge.invoke.mockResolvedValue([]);
  const props = {
    reference: "T-KQ990",
    projects: [],
    active: true,
    trashed: false,
  };
  const view = render(<Activity {...props} />);
  fireEvent.click(screen.getByRole("button", { name: "Write an update…" }));
  fireEvent.pointerDown(
    screen.getByRole("button", { name: "Add details or a Document" }),
    { button: 0, ctrlKey: false },
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: "Add details" }));
  expect(await screen.findByText("Details")).toBeTruthy();
  fireEvent.focus(
    within(await screen.findByRole("region", { name: "Details" })).getByRole(
      "textbox",
    ),
  );
  expect(
    screen.getAllByRole("button", { name: "Edit Markdown source" }),
  ).toHaveLength(1);
  fireEvent.click(screen.getByRole("button", { name: "Edit Markdown source" }));
  fireEvent.change(screen.getByRole("textbox", { name: "Details source" }), {
    target: { value: "Evidence **draft**" },
  });
  view.unmount();
  render(<Activity {...props} />);
  expect(await screen.findByText("Details")).toBeTruthy();
  fireEvent.focus(
    within(await screen.findByRole("region", { name: "Details" })).getByRole(
      "textbox",
    ),
  );
  expect(
    screen.getAllByRole("button", { name: "Edit Markdown source" }),
  ).toHaveLength(1);
  fireEvent.click(screen.getByRole("button", { name: "Edit Markdown source" }));
  expect(
    screen.getByRole("textbox", { name: "Details source" }),
  ).toHaveProperty("value", "Evidence **draft**");
});

test("retries a failed details post with the same request identity and draft", async () => {
  let attempts = 0;
  bridge.invoke.mockImplementation((command: string) => {
    if (command === "activity_feed") return Promise.resolve([]);
    if (command === "add_activity_with_details") {
      attempts++;
      return Promise.reject(new Error("Connection lost"));
    }
    return Promise.resolve([]);
  });
  localStorage.setItem("ticketd:activity-draft:T-KQ991", "Brief");
  localStorage.setItem("ticketd:activity-details:T-KQ991", "Evidence");
  render(<Activity reference="T-KQ991" projects={[]} active trashed={false} />);
  fireEvent.click(await screen.findByRole("button", { name: "Post update" }));
  await screen.findByRole("alert");
  fireEvent.click(screen.getByRole("button", { name: "Post update" }));
  await waitFor(() => expect(attempts).toBe(2));
  const calls = bridge.invoke.mock.calls.filter(
    ([command]) => command === "add_activity_with_details",
  );
  expect(calls[0]?.[1]).toMatchObject({ brief: "Brief", details: "Evidence" });
  expect(calls[1]?.[1]).toEqual(calls[0]?.[1]);
  expect(localStorage.getItem("ticketd:activity-details:T-KQ991")).toBe(
    "Evidence",
  );
});

test("retries a brief-only post with the same request identity", async () => {
  bridge.invoke.mockImplementation((command: string) => {
    if (command === "add_activity_with_details")
      return Promise.reject(new Error("Connection lost"));
    return Promise.resolve([]);
  });
  localStorage.setItem("ticketd:activity-draft:T-KQ993", "Brief");
  render(<Activity reference="T-KQ993" projects={[]} active trashed={false} />);
  fireEvent.click(await screen.findByRole("button", { name: "Post update" }));
  await screen.findByRole("alert");
  fireEvent.click(screen.getByRole("button", { name: "Post update" }));
  await waitFor(() =>
    expect(
      bridge.invoke.mock.calls.filter(
        ([command]) => command === "add_activity_with_details",
      ),
    ).toHaveLength(2),
  );
  const calls = bridge.invoke.mock.calls.filter(
    ([command]) => command === "add_activity_with_details",
  );
  expect(calls[0]?.[1]).toMatchObject({
    brief: "Brief",
    details: null,
    existingDocumentId: null,
  });
  expect(calls[1]?.[1]).toEqual(calls[0]?.[1]);
});

test("restores a selected supporting Document after navigation", async () => {
  bridge.invoke.mockImplementation((command: string) => {
    if (command === "recent_documents")
      return Promise.resolve([{ id: "doc-1", heading: "Investigation" }]);
    if (command === "show_document")
      return Promise.resolve({
        id: "doc-1",
        title: "Investigation",
        body: "",
        created_at: "2026-01-01",
        updated_at: "2026-01-01",
        trashed: false,
      });
    return Promise.resolve([]);
  });
  const props = {
    reference: "T-KQ992",
    projects: [],
    active: true,
    trashed: false,
  };
  const view = render(<Activity {...props} />);
  fireEvent.click(screen.getByRole("button", { name: "Write an update…" }));
  // The Document picker opens in a popover after the composer mounted, which measures its trigger.
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  fireEvent.pointerDown(
    screen.getByRole("button", { name: "Add details or a Document" }),
    { button: 0, ctrlKey: false },
  );
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Use a Document as details…" }),
  );
  fireEvent.click(await screen.findByRole("option", { name: /Investigation/ }));
  view.unmount();
  render(<Activity {...props} />);
  // The attached Document is a chip with its own remove button (DB-07).
  expect(await screen.findByText("Investigation")).toBeTruthy();
  expect(
    screen.getByRole("button", { name: "Remove attached Document" }),
  ).toBeTruthy();
});

test("a brief of only whitespace entities cannot be posted", async () => {
  render(<Activity reference="T-KQ993" projects={[]} active trashed={false} />);
  fireEvent.click(screen.getByRole("button", { name: "Write an update…" }));
  expect(screen.getByRole("button", { name: "Post update" })).toHaveProperty(
    "disabled",
    true,
  );
});

test("opens the exact supporting Document from its update", async () => {
  bridge.invoke.mockImplementation((command: string) => {
    if (command === "activity_feed")
      return Promise.resolve([
        {
          type: "authored",
          activity: {
            id: "activity-1",
            ticket_id: "ticket-1",
            brief: "Progress",
            reported_at: "2026-01-01",
            updated_at: "2026-01-01",
            editing_agent: null,
            supporting_document_id: "doc-exact",
          },
        },
      ]);
    if (command === "open_document")
      return Promise.resolve({
        id: "doc-exact",
        title: null,
        origin_brief: "Progress",
        body: "Evidence",
        created_at: "2026-01-01",
        updated_at: "2026-01-01",
        trashed: true,
      });
    return Promise.resolve([]);
  });
  const open = vi.fn();
  render(
    <DocumentNavigation.Provider value={open}>
      <Activity reference="T-KQ993" projects={[]} active trashed={false} />
    </DocumentNavigation.Provider>,
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "Details · Document Open" }),
  );
  expect(open).toHaveBeenCalledWith("doc-exact");
});

test("offers refresh when the requested update was removed", async () => {
  bridge.invoke.mockImplementation((command: string) => {
    if (command === "get_activity") return Promise.resolve(null);
    if (command === "activity_feed") return Promise.resolve([]);
    throw new Error(`Unexpected command: ${command}`);
  });
  render(
    <Activity
      reference="T-KQ1"
      projects={[]}
      active
      trashed={false}
      target={{ id: "removed", key: 1 }}
    />,
  );
  await screen.findByText(/update is no longer available/i);
  const lookups = () =>
    bridge.invoke.mock.calls.filter(([command]) => command === "get_activity")
      .length;
  expect(lookups()).toBe(1);
  fireEvent.click(screen.getByRole("button", { name: "Refresh updates" }));
  await waitFor(() => expect(lookups()).toBe(2));
  // The update is still gone, so the notice is dismissed rather than kept.
  expect(screen.queryByText(/update is no longer available/i)).toBeNull();
});

test("restores the whole draft, brief, details and attached Document, from one object", async () => {
  bridge.invoke.mockImplementation((command: string) => {
    if (command === "show_document")
      return Promise.resolve({
        id: "doc-1",
        title: "Investigation",
        body: "",
        created_at: "2026-01-01",
        updated_at: "2026-01-01",
        trashed: false,
      });
    return Promise.resolve([]);
  });
  localStorage.setItem(
    "ticketd:activity-draft:T-KQ994",
    JSON.stringify({ brief: "Brief", details: "More", support: "doc-1" }),
  );
  render(<Activity reference="T-KQ994" projects={[]} active trashed={false} />);
  expect(await screen.findByText("Investigation")).toBeTruthy();
  expect(await screen.findByText("Brief")).toBeTruthy();
  expect(screen.getByText("Draft saved")).toBeTruthy();
});

test("opening the composer puts the caret in the update editor", async () => {
  bridge.invoke.mockImplementation(() => Promise.resolve([]));
  render(<Activity reference="T-KQ77" projects={[]} active trashed={false} />);
  fireEvent.click(screen.getByRole("button", { name: "Write an update…" }));
  await screen.findByRole(
    "button",
    { name: "Edit Markdown source" },
    { timeout: 5000 },
  );
  await waitFor(() =>
    expect(
      document.activeElement?.closest(".activity-composer"),
    ).not.toBeNull(),
  );
});

function page(from: number, count: number) {
  return Array.from({ length: count }, (_, index) => ({
    type: "authored",
    activity: {
      ...original,
      id: `n-${from + index}`,
      brief: `Update ${from + index}`,
    },
  }));
}

test("shows more activity a page at a time, and a change re-reads every page shown", async () => {
  const signal = fakeChangeSignal();
  bridge.invoke.mockImplementation(
    async (command: string, args?: { offset: number }) => {
      if (command === "activity_update_count") return 53;
      if (command === "activity_feed")
        return args!.offset === 0 ? page(0, 50) : page(50, 3);
      throw new Error(`Unexpected ${command}`);
    },
  );
  render(<Activity {...props} reference="T-KQ90" signal={signal} />);
  fireEvent.click(screen.getByRole("radio", { name: "All" }));
  await screen.findByText("Update 0");
  // The read gives no total, so a full page can only say "at least 50".
  expect(screen.getByRole("heading", { name: "Activity 50+" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Show more activity" }));
  await screen.findByText("Update 52");
  expect(screen.getByRole("heading", { name: "Activity 53" })).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: "Show more activity" }),
  ).toBeNull();
  const offsets = () =>
    bridge.invoke.mock.calls
      .filter(
        ([command, args]) =>
          command === "activity_feed" &&
          !(args as { updatesOnly?: boolean }).updatesOnly,
      )
      .map(([, args]) => (args as { offset: number }).offset);
  expect(offsets()).toEqual([0, 50]);
  await act(async () => signal.change());
  await waitFor(() => expect(offsets()).toEqual([0, 50, 0, 50]));
  expect(screen.getByText("Update 52")).toBeTruthy();
});

test("posting an update reads the feed again once", async () => {
  let saved: ReturnType<typeof page> = [];
  bridge.invoke.mockImplementation(async (command: string) => {
    if (command === "activity_feed") return saved;
    if (command === "add_activity_with_details") {
      saved = page(0, 1);
      return saved[0]!.activity;
    }
    throw new Error(`Unexpected ${command}`);
  });
  render(<Activity {...props} reference="T-KQ91" />);
  fireEvent.click(
    await screen.findByRole("button", { name: "Write an update…" }),
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "Edit Markdown source" }),
  );
  fireEvent.change(screen.getByRole("textbox", { name: "New update source" }), {
    target: { value: "Posted" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Post update" }));
  await screen.findByText("Update 0");
  expect(
    bridge.invoke.mock.calls.filter(
      ([command, args]) =>
        command === "activity_feed" &&
        Boolean((args as { updatesOnly?: boolean }).updatesOnly),
    ),
  ).toHaveLength(2);
});

test("an edited update that was reached by a link shows its new text at once, before the re-read returns", async () => {
  const older = {
    id: "older",
    ticket_id: "ticket-1",
    brief: "Earlier update",
    reported_at: "2026-01-01T00:00:00Z",
    updated_at: "2026-01-01T00:00:00Z",
    editing_agent: null,
    supporting_document_id: null,
  };
  let saved = { ...older };
  let held: Promise<typeof older> | null = null;
  let release: () => void = () => {};
  bridge.invoke.mockImplementation(
    async (command: string, args?: { patch: { brief: string } }) => {
      if (command === "get_activity") return held ?? saved;
      if (command === "activity_feed") return [];
      if (command === "show_ticket") return ticketFor("T-KQ1");
      if (command === "edit_activity") {
        saved = { ...saved, brief: args!.patch.brief };
        // The read that follows the save is slow to answer.
        held = new Promise((resolve) => {
          release = () => resolve(saved);
        });
        return saved;
      }
      throw new Error(`Unexpected command: ${command}`);
    },
  );
  render(
    <Activity
      reference="T-KQ1"
      projects={[]}
      active
      trashed={false}
      target={{ id: "older", key: 1 }}
    />,
  );
  await screen.findByText("Earlier update");
  fireEvent.pointerDown(
    screen.getByRole("button", { name: /Actions for update from/ }),
    { button: 0, ctrlKey: false },
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: "Edit update" }));
  fireEvent.click(
    await within(screen.getByRole("form", { name: "Edit update" })).findByRole(
      "button",
      { name: "Edit Markdown source" },
    ),
  );
  fireEvent.change(
    screen.getByRole("textbox", { name: "Edit update source" }),
    { target: { value: "Edited earlier update" } },
  );
  fireEvent.click(screen.getByRole("button", { name: "Save update" }));
  await waitFor(() =>
    expect(screen.queryByRole("form", { name: "Edit update" })).toBeNull(),
  );
  // The save is done and the re-read is still out: the new text shows now.
  expect(screen.getByText("Edited earlier update")).toBeTruthy();
  expect(screen.queryByText("Earlier update")).toBeNull();
  await act(async () => release());
  expect(await screen.findByText("Edited earlier update")).toBeTruthy();
});

describe("an update this window edited", () => {
  const original = {
    id: "older",
    ticket_id: "ticket-1",
    brief: "Earlier update",
    reported_at: "2026-01-01T00:00:00Z",
    updated_at: "2026-01-01T00:00:00Z",
    editing_agent: null,
    supporting_document_id: null,
  };
  let saved: typeof original;
  let held: Promise<unknown> | null;
  let release: () => void;
  let failFeed: boolean;
  /** The linked update is not on a loaded page of the feed. */
  let feedEmpty: boolean;
  beforeEach(() => {
    saved = { ...original };
    held = null;
    release = () => {};
    failFeed = false;
    feedEmpty = false;
    bridge.invoke.mockImplementation(
      async (command: string, args?: { patch: { brief: string } }) => {
        if (command === "get_activity") return held ?? saved;
        if (command === "activity_feed") {
          if (failFeed) throw new Error("database is busy");
          if (feedEmpty) return [];
          return held ?? [{ type: "authored", activity: saved }];
        }
        if (command === "ticket_history") return [];
        if (command === "show_ticket") return ticketFor("T-KQ1");
        if (command === "edit_activity") {
          saved = { ...saved, brief: args!.patch.brief };
          return saved;
        }
        throw new Error(`Unexpected command: ${command}`);
      },
    );
  });

  async function edit(text: string) {
    fireEvent.pointerDown(
      await screen.findByRole("button", { name: /Actions for update from/ }),
      { button: 0, ctrlKey: false },
    );
    fireEvent.click(
      await screen.findByRole("menuitem", { name: "Edit update" }),
    );
    fireEvent.click(
      await within(
        screen.getByRole("form", { name: "Edit update" }),
      ).findByRole("button", { name: "Edit Markdown source" }),
    );
    fireEvent.change(
      screen.getByRole("textbox", { name: "Edit update source" }),
      { target: { value: text } },
    );
    fireEvent.click(screen.getByRole("button", { name: "Save update" }));
  }

  test("its feed row shows the new text at once, while the re-read is out", async () => {
    const signal = fakeChangeSignal();
    render(
      <Activity
        reference="T-KQ1"
        projects={[]}
        active
        trashed={false}
        signal={signal}
      />,
    );
    await screen.findByText("Earlier update");
    held = new Promise((resolve) => {
      release = () => resolve([{ type: "authored", activity: saved }]);
    });
    await edit("Edited earlier update");
    await waitFor(() =>
      expect(screen.queryByRole("form", { name: "Edit update" })).toBeNull(),
    );
    expect(screen.getByText("Edited earlier update")).toBeTruthy();
    expect(screen.queryByText("Earlier update")).toBeNull();
    await act(async () => release());
  });

  test("a later outside edit replaces it, and a held or failed re-read then shows the outside edit", async () => {
    feedEmpty = true;
    const signal = fakeChangeSignal();
    render(
      <Activity
        reference="T-KQ1"
        projects={[]}
        active
        trashed={false}
        target={{ id: "older", key: 1 }}
        signal={signal}
      />,
    );
    await screen.findByText("Earlier update");
    await edit("My edit");
    await screen.findByText("My edit");
    await act(async () => {});

    saved = { ...saved, brief: "Agent's later edit" };
    await act(async () => signal.change());
    await screen.findByText("Agent's later edit");

    held = new Promise((resolve) => {
      release = () => resolve(saved);
    });
    await act(async () => signal.change());
    expect(screen.queryByText("My edit")).toBeNull();
    expect(screen.getByText("Agent's later edit")).toBeTruthy();
    await act(async () => {
      held = null;
      release();
    });

    failFeed = true;
    await act(async () => signal.change());
    expect(screen.queryByText("My edit")).toBeNull();
    expect(screen.getByText("Agent's later edit")).toBeTruthy();
  });

  test("a draft store that fails after the edit was saved does not say the save failed", async () => {
    const put = vi.fn().mockRejectedValue(new Error("draft store is full"));
    const recovery: DraftRecovery = {
      active: true,
      retry: () => {},
      read: () => null,
      put,
      flush: async () => {},
      reloadAfterRestore: async () => {},
    };
    render(
      <DraftRecoveryContext value={recovery}>
        <Activity reference="T-KQ1" projects={[]} active trashed={false} />
      </DraftRecoveryContext>,
    );
    await screen.findByText("Earlier update");
    await edit("Edited earlier update");
    expect(await screen.findByText("Edited earlier update")).toBeTruthy();
    await waitFor(() =>
      expect(screen.queryByRole("form", { name: "Edit update" })).toBeNull(),
    );
    expect(screen.queryByText(/Couldn't save the update/)).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(
      bridge.invoke.mock.calls.filter(
        ([command]) => command === "edit_activity",
      ),
    ).toHaveLength(1);
  });
});

test("a saved update shows an attachment link alone on its line as a card", async () => {
  const uri = "ticketd://attachment/workspace/log-1";
  const log = {
    id: "log-1",
    display_name: "e2e-run.log",
    original_filename: "e2e-run.log",
    size_bytes: 2516582,
    kind: "local_snapshot",
    locator: "log-1/bytes/e2e-run.log",
  };
  const note = {
    id: "with-file",
    ticket_id: "ticket-1",
    brief: `The run log is below.\n\n<${uri}>\n\nSee [the log](${uri}) too.`,
    reported_at: "2026-01-01T00:00:00Z",
    updated_at: "2026-01-01T00:00:00Z",
    editing_agent: null,
  };
  bridge.invoke.mockImplementation(async (command: string) => {
    if (command === "get_activity") return note;
    if (command === "activity_feed")
      return [{ type: "authored", activity: note }];
    if (command === "ticket_history") return [];
    if (command === "resolve_attachment_uri") return log;
    if (command === "attachment_availability")
      return (args as { ids: string[] }).ids.map((id) => ({
        id,
        state: "downloaded",
        progress: null,
      }));
    throw new Error(`Unexpected command: ${command}`);
  });
  render(
    <Activity
      reference="T-KQ1"
      projects={[]}
      active
      trashed={false}
      latestNoteId="with-file"
    />,
  );
  const card = await screen.findByRole("button", { name: "e2e-run.log" });
  expect(card.closest(".file-card")).not.toBeNull();
  expect(card.textContent).toContain("Log · 2.4 MB");
  // The link inside the sentence stays a link.
  const link = screen.getByRole("button", { name: "the log" });
  expect(link.closest(".file-card")).toBeNull();
});

test("deleting an update uses ConfirmPopover with safe Cancel focus, Escape return, and inline error retry", async () => {
  let fail = true;
  let feed = [
    {
      type: "authored" as const,
      activity: {
        id: "u1",
        ticket_id: "ticket-1",
        brief: "Authored outcome to remove",
        reported_at: "2026-01-01T00:00:00Z",
        updated_at: "2026-01-01T00:00:00Z",
        editing_agent: null,
        supporting_document_id: "doc-1",
      },
    },
  ];
  bridge.invoke.mockImplementation(async (command: string) => {
    if (command === "activity_feed") return feed;
    if (command === "ticket_history") return [];
    if (command === "list_documents") return [];
    if (command === "list_sources") return [];
    if (command === "delete_activity") {
      if (fail) throw "database is locked";
      feed = [];
      return null;
    }
    return [];
  });

  render(<Activity reference="T-KQ1" projects={[]} active trashed={false} />);

  await screen.findByText("Authored outcome to remove");
  const trigger = screen.getByRole("button", {
    name: /Actions for update from/,
  });
  trigger.focus();
  fireEvent.keyDown(trigger, { key: "Enter" });
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Delete update…" }),
  );

  const confirm = await screen.findByRole("alertdialog", {
    name: "Delete this update?",
  });
  expect(
    within(confirm).getByText("Its details stay in Documents."),
  ).toBeTruthy();
  expect(
    confirm.querySelector('[data-slot="confirm-popover-icon"] svg'),
  ).not.toBeNull();
  expect(
    confirm
      .querySelector('[data-slot="popover-footer"]')
      ?.getAttribute("data-variant"),
  ).toBe("actions");

  const cancel = within(confirm).getByRole("button", { name: "Cancel" });
  expect(cancel.querySelector("svg")).toBeNull();
  const deleteButton = within(confirm).getByRole("button", {
    name: "Delete update",
  });
  expect(deleteButton.querySelector("svg")).not.toBeNull();
  await waitFor(() => expect(document.activeElement).toBe(cancel));

  fireEvent.keyDown(cancel, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
  await waitFor(() => expect(document.activeElement).toBe(trigger));

  trigger.focus();
  fireEvent.keyDown(trigger, { key: "Enter" });
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Delete update…" }),
  );
  const reopened = await screen.findByRole("alertdialog", {
    name: "Delete this update?",
  });
  fireEvent.click(
    within(reopened).getByRole("button", { name: "Delete update" }),
  );
  expect(
    await within(reopened).findByText(/Couldn't delete the update/),
  ).toBeTruthy();
  expect(screen.getByText("Authored outcome to remove")).toBeTruthy();

  fail = false;
  fireEvent.click(
    within(reopened).getByRole("button", { name: "Delete update" }),
  );
  await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
  expect(
    bridge.invoke.mock.calls.filter(
      ([command]) => command === "delete_activity",
    ),
  ).toHaveLength(2);
});

test("right-clicking an update opens Reply, Edit update, Copy text and an anchored Delete update… confirm with Cancel focused", async () => {
  let feed = [
    {
      type: "authored" as const,
      activity: {
        id: "u1",
        ticket_id: "ticket-1",
        brief: "Authored outcome to remove",
        reported_at: "2026-01-01T00:00:00Z",
        updated_at: "2026-01-01T00:00:00Z",
        editing_agent: null,
        supporting_document_id: null,
      },
    },
  ];
  bridge.invoke.mockImplementation(async (command: string) => {
    if (command === "activity_feed") return feed;
    if (command === "ticket_history") return [];
    if (command === "list_documents") return [];
    if (command === "list_sources") return [];
    if (command === "delete_activity") {
      feed = [];
      return null;
    }
    return [];
  });

  render(<Activity reference="T-KQ1" projects={[]} active trashed={false} />);

  const text = await screen.findByText("Authored outcome to remove");
  fireEvent.contextMenu(text);
  const menu = await screen.findByRole("menu", { name: "Update actions" });
  expect(
    within(menu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent),
  ).toEqual(["Reply", "Edit update", "Copy text", "Delete update…"]);
  fireEvent.click(
    within(menu).getByRole("menuitem", { name: "Delete update…" }),
  );

  const confirm = await screen.findByRole("alertdialog", {
    name: "Delete this update?",
  });
  const cancel = within(confirm).getByRole("button", { name: "Cancel" });
  await waitFor(() => expect(document.activeElement).toBe(cancel));
  expect(bridge.invoke).not.toHaveBeenCalledWith(
    "delete_activity",
    expect.anything(),
  );

  fireEvent.click(
    within(confirm).getByRole("button", { name: "Delete update" }),
  );
  await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
  expect(bridge.invoke).toHaveBeenCalledWith("delete_activity", {
    reference: "T-KQ1",
    id: "u1",
  });
});

test("T-UB729: failed composer submission renders FailureAlert inline inside the composer without portaling across the right rail and preserves focus and draft", async () => {
  let fail = true;
  let saved: {
    type: "authored";
    activity: {
      id: string;
      ticket_id: string;
      brief: string;
      reported_at: string;
      updated_at: string;
      editing_agent: string | null;
      supporting_document_id: string | null;
    };
  }[] = [];
  bridge.invoke.mockImplementation(
    async (command: string, args?: { brief?: string }) => {
      if (command === "activity_feed") return saved;
      if (command === "ticket_history") return [];
      if (command === "add_activity_with_details") {
        if (fail) throw new Error("Workspace temporarily read-only");
        const created = {
          id: "posted-1",
          ticket_id: "ticket-1",
          brief: args?.brief ?? "",
          reported_at: "2026-01-01T00:00:00Z",
          updated_at: "2026-01-01T00:00:00Z",
          editing_agent: null,
          supporting_document_id: null,
        };
        saved = [{ type: "authored", activity: created }];
        return created;
      }
      throw new Error(`Unexpected ${command}`);
    },
  );

  render(
    <div className="ticket-detail">
      <div className="detail-document">
        <Activity reference="T-UB729" projects={[]} active trashed={false} />
      </div>
      <aside className="ticket-detail-rail" aria-label="Ticket details">
        Rail
      </aside>
    </div>,
  );

  fireEvent.click(screen.getByRole("button", { name: "Write an update…" }));
  fireEvent.click(
    await screen.findByRole("button", { name: "Edit Markdown source" }),
  );
  const briefField = screen.getByRole("textbox", { name: "New update source" });
  fireEvent.change(briefField, {
    target: { value: "Signature rotation verified locally" },
  });

  fireEvent.pointerDown(
    screen.getByRole("button", { name: "Add details or a Document" }),
    { button: 0, ctrlKey: false },
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: "Add details" }));
  const detailsRegion = await screen.findByRole("region", { name: "Details" });
  fireEvent.focus(within(detailsRegion).getByRole("textbox"));
  fireEvent.click(screen.getByRole("button", { name: "Edit Markdown source" }));
  const detailsField = screen.getByRole("textbox", { name: "Details source" });
  fireEvent.change(detailsField, {
    target: { value: "cargo test -> 28 passed" },
  });

  briefField.focus();
  fireEvent.click(screen.getByRole("button", { name: "Post update" }));

  const alert = await screen.findByRole("alert");
  const composer = document.querySelector(".activity-composer") as HTMLElement;
  const rail = screen.getByRole("complementary", { name: "Ticket details" });

  expect(composer.contains(alert)).toBe(true);
  expect(alert.closest(".floating-edit-position")).toBeNull();
  expect(document.querySelector(".floating-edit-feedback")).toBeNull();
  expect(rail.contains(alert)).toBe(false);
  expect(composer.querySelector(".activity-composer-row")).not.toBeNull();
  expect(briefField).toHaveProperty(
    "value",
    "Signature rotation verified locally",
  );
  expect(detailsField).toHaveProperty("value", "cargo test -> 28 passed");
  expect(composer.contains(document.activeElement)).toBe(true);

  fail = false;
  const retryButton = within(alert).getByRole("button", { name: "Retry" });
  retryButton.focus();
  fireEvent.click(retryButton);
  await waitFor(() =>
    expect(
      screen.queryByRole("textbox", { name: "New update source" }),
    ).toBeNull(),
  );
  expect(
    await screen.findByText("Signature rotation verified locally"),
  ).toBeTruthy();
});

test("T-UB729: restores composer focus when submitting via Post update drops button focus on failure", async () => {
  let rejectPost: (reason: Error) => void = () => {};
  bridge.invoke.mockImplementation((command: string) => {
    if (command === "activity_feed" || command === "ticket_history")
      return Promise.resolve([]);
    if (command === "add_activity_with_details") {
      return new Promise((_resolve, reject) => {
        rejectPost = reject;
      });
    }
    return Promise.resolve([]);
  });

  render(
    <Activity reference="T-UB729-focus" projects={[]} active trashed={false} />,
  );
  fireEvent.click(screen.getByRole("button", { name: "Write an update…" }));
  fireEvent.click(
    await screen.findByRole("button", { name: "Edit Markdown source" }),
  );
  const briefField = screen.getByRole("textbox", { name: "New update source" });
  fireEvent.change(briefField, { target: { value: "Keep focus on failure" } });

  const postButton = screen.getByRole("button", { name: "Post update" });
  postButton.focus();
  fireEvent.click(postButton);
  await waitFor(() =>
    expect(bridge.invoke).toHaveBeenCalledWith(
      "add_activity_with_details",
      expect.anything(),
    ),
  );
  // Real browsers blur a disabled submit button to document.body while pending;
  // jsdom ignores .blur() on disabled buttons, so move focus off and detach.
  const transient = document.createElement("button");
  document.body.appendChild(transient);
  transient.focus();
  transient.remove();
  expect(document.activeElement).toBe(document.body);
  rejectPost(new Error("Read-only workspace"));
  const alert = await screen.findByRole("alert");
  const composer = document.querySelector(".activity-composer") as HTMLElement;
  expect(composer.contains(alert)).toBe(true);
  await waitFor(() =>
    expect(composer.contains(document.activeElement)).toBe(true),
  );
  expect(document.activeElement).toBe(briefField);
});

test("waits 300 ms before showing Loading activity and withholds empty states until settled", async () => {
  vi.useFakeTimers();
  const feed = deferred<unknown[]>();
  bridge.invoke.mockImplementation((command: string) => {
    if (command === "activity_feed") return feed.promise;
    return Promise.resolve([]);
  });

  render(
    <Activity reference="T-WAIT-1" projects={[]} active trashed={false} />,
  );

  act(() => vi.advanceTimersByTime(299));
  expect(screen.queryByText("Loading activity…")).toBeNull();
  expect(screen.queryByText(/No (activity|updates)/)).toBeNull();

  act(() => vi.advanceTimersByTime(1));
  expect(screen.getByText("Loading activity…")).toBeTruthy();

  await act(async () => {
    feed.resolve([]);
  });
  expect(screen.queryByText("Loading activity…")).toBeNull();
});
