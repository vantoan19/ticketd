// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render as rtlRender,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Documents } from "./Documents";
import { documents, type DocumentSummary } from "./api";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { deferred } from "@/lib/workspace-reads/test-support";
import { TestReads } from "@/lib/workspace-reads/testing";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import userEvent from "@testing-library/user-event";
import type { ReactElement } from "react";

window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

const render = (ui: ReactElement) => rtlRender(ui, { wrapper: TestReads });

vi.mock("./api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./api")>()),
  documents: {
    currentWork: vi.fn(),
    links: vi.fn().mockResolvedValue([[], []]),
    row: vi.fn().mockResolvedValue({
      id: "d1",
      heading: "",
      plans: [],
      tickets: [],
      tags: [],
    }),
    recent: vi.fn(),
    trash: vi.fn(),
    pins: vi.fn().mockResolvedValue([]),
    tags: vi.fn().mockResolvedValue([]),
    search: vi.fn(),
    pin: vi.fn(),
    version: vi.fn().mockResolvedValue(["now", false]),
    tag: vi.fn(),
    setOrdinaryTag: vi.fn(),
    open: vi.fn(),
    show: vi.fn(),
    setTrashed: vi.fn(),
    save: vi.fn(),
  },
}));
const drawn = vi.hoisted(() => ({ rows: [] as string[] }));
vi.mock("./row-context", async (importOriginal) => {
  const original = await importOriginal<typeof import("./row-context")>();
  return {
    ...original,
    // Every row asks for this as it draws.
    documentRowContext: (doc: DocumentSummary) => {
      drawn.rows.push(doc.heading);
      return original.documentRowContext(doc);
    },
  };
});
vi.mock("@/features/markdown/LazyMarkdownEditor", () => ({
  LazyMarkdownEditor: ({ value }: { value: string }) => <p>{value}</p>,
}));
beforeEach(() => {
  // These tests browse Recent; Current work has its own file.
  localStorage.setItem(
    "ticketd.preferences",
    JSON.stringify({ documentsView: "recent" }),
  );
  vi.mocked(documents.currentWork).mockResolvedValue({
    groups: [],
    finished: 0,
    unlinked: 0,
    trashed: 0,
  });
});
const openTrash = async () => {
  fireEvent.pointerDown(
    await screen.findByRole("button", { name: "Display" }),
    {
      button: 0,
      ctrlKey: false,
    },
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: /^Trash/ }));
};
afterEach(() => {
  cleanup();
  clearMocks();
  vi.clearAllMocks();
});
it("moves a Document to Trash and restores it from Trash navigation", async () => {
  const doc = {
    id: "d1",
    title: "Context",
    body: "Preserved",
    created_at: "now",
    updated_at: "now",
    trashed: false,
  };
  let trashed = false;
  vi.mocked(documents.recent).mockImplementation(async () =>
    trashed ? [] : [{ id: doc.id, heading: doc.title }],
  );
  vi.mocked(documents.trash).mockImplementation(async () =>
    trashed ? [{ id: doc.id, heading: doc.title }] : [],
  );
  vi.mocked(documents.open).mockImplementation(async () => ({
    ...doc,
    trashed,
  }));
  vi.mocked(documents.setTrashed).mockImplementation(async (_id, value) => {
    trashed = value;
    return { ...doc, trashed };
  });
  render(
    <Documents
      active
      capture={false}
      onCaptureClose={vi.fn()}
      currentTicket={null}
      onOpenTicket={vi.fn()}
      onOpenPlan={vi.fn()}
      target={null}
    />,
  );
  fireEvent.click(await screen.findByRole("button", { name: "Context" }));
  fireEvent.pointerDown(
    await screen.findByRole("button", { name: "Document actions" }),
    { button: 0, ctrlKey: false },
  );
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Move to Trash" }),
  );
  await screen.findByText("In Trash");
  fireEvent.click(screen.getByRole("button", { name: "Back to Documents" }));
  await waitFor(() =>
    expect(screen.queryByRole("button", { name: "Context" })).toBeNull(),
  );
  await openTrash();
  fireEvent.click(await screen.findByRole("button", { name: "Context" }));
  expect(await screen.findByText("Preserved")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Restore" }));
  await screen.findByRole("button", { name: "Document actions" });
});

it("arranges its own entrance: the header, then the list, a stagger step apart", async () => {
  vi.mocked(documents.recent).mockResolvedValue([
    { id: "d1", heading: "Context" },
  ]);
  const { container } = render(
    <Documents
      active
      capture={false}
      onCaptureClose={vi.fn()}
      currentTicket={null}
      onOpenTicket={vi.fn()}
      onOpenPlan={vi.fn()}
      target={null}
    />,
  );
  await screen.findByRole("button", { name: "Context" });
  expect(
    container
      .querySelector(".documents-page")
      ?.hasAttribute("data-own-entrance"),
  ).toBe(true);
  const steps = [...container.querySelectorAll<HTMLElement>("[data-enter]")];
  expect(
    steps.map((step) => step.style.getPropertyValue("--enter-step")),
  ).toEqual(["0", "1"]);
  // The header keeps its place at the top of the scrolling list.
  expect(steps[0]?.className).toBe("documents-list-head");
  expect(steps[0]?.querySelector('[data-slot="pane-header"]')).not.toBeNull();
  expect(steps[1]?.textContent).toContain("Context");
});

it("searches and opens a result using keyboard accessible controls", async () => {
  vi.mocked(documents.recent).mockResolvedValue([]);
  vi.mocked(documents.trash).mockResolvedValue([]);
  vi.mocked(documents.search).mockResolvedValue([
    { id: "1", heading: "Compass", snippet: "a compass" },
  ]);
  vi.mocked(documents.open).mockResolvedValue({
    id: "1",
    title: "Compass",
    body: "a compass",
    created_at: "now",
    updated_at: "now",
    trashed: false,
  });
  render(
    <Documents
      active
      capture={false}
      onCaptureClose={vi.fn()}
      currentTicket={null}
      onOpenTicket={vi.fn()}
      onOpenPlan={vi.fn()}
      target={null}
    />,
  );
  fireEvent.click(screen.getByRole("button", { name: "Search Documents" }));
  fireEvent.change(
    screen.getByRole("searchbox", { name: "Search Documents" }),
    {
      target: { value: "compass" },
    },
  );
  const result = await screen.findByRole("button", { name: "Compass" });
  result.focus();
  expect(document.activeElement).toBe(result);
  fireEvent.click(result);
  await waitFor(() => expect(documents.open).toHaveBeenCalledWith("1"));
});

it("offers a clear way back from an empty Document search", async () => {
  vi.mocked(documents.recent).mockResolvedValue([]);
  vi.mocked(documents.search).mockResolvedValue([]);
  render(
    <Documents
      active
      capture={false}
      onCaptureClose={vi.fn()}
      currentTicket={null}
      onOpenTicket={vi.fn()}
      onOpenPlan={vi.fn()}
      target={null}
    />,
  );
  fireEvent.click(screen.getByRole("button", { name: "Search Documents" }));
  fireEvent.change(
    screen.getByRole("searchbox", { name: "Search Documents" }),
    {
      target: { value: "missing" },
    },
  );
  await screen.findByText(/No Documents match .missing./);
  fireEvent.click(screen.getByRole("button", { name: "Clear search" }));
  expect(
    (screen.getByLabelText("Search Documents") as HTMLInputElement).value,
  ).toBe("");
  expect(screen.queryByRole("button", { name: "Next" })).toBeNull();
});

it("shows snippet, tags and date per row, highlights matches and refocuses search on Clear", async () => {
  vi.mocked(documents.recent).mockResolvedValue([
    {
      id: "1",
      heading: "Plan",
      snippet: "First plan text",
      tags: ["spec"],
      updated_at: new Date().toISOString(),
    },
  ]);
  vi.mocked(documents.search).mockResolvedValue([
    { id: "1", heading: "Plan", snippet: "First plan text", tags: ["spec"] },
  ]);
  render(
    <Documents
      active
      capture={false}
      onCaptureClose={vi.fn()}
      currentTicket={null}
      onOpenTicket={vi.fn()}
      onOpenPlan={vi.fn()}
      target={null}
    />,
  );
  // A row is the title and one meta line; the snippet shows in search results.
  const time = await screen.findByText(
    new Date().toLocaleTimeString(undefined, {
      hour: "numeric",
      minute: "2-digit",
    }),
  );
  expect(time.tagName).toBe("TIME");
  expect(screen.queryByText("First plan text")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Search Documents" }));
  fireEvent.change(
    screen.getByRole("searchbox", { name: "Search Documents" }),
    {
      target: { value: "plan" },
    },
  );
  await screen.findByText("1 result: 1 in titles");
  // The title "Plan" matches the query, so the mark keeps the title's own letters.
  expect(document.querySelector("mark")?.textContent).toBe("Plan");
  fireEvent.click(screen.getByRole("button", { name: "Clear search" }));
  expect(document.activeElement).toBe(
    screen.getByLabelText("Search Documents"),
  );
});

it("disables tagging, linking and ticket creation for a trashed Document", async () => {
  vi.mocked(documents.recent).mockResolvedValue([]);
  vi.mocked(documents.open).mockResolvedValue({
    id: "1",
    title: "Old",
    body: "x",
    created_at: "now",
    updated_at: "now",
    trashed: true,
  });
  render(
    <Documents
      active
      capture={false}
      onCaptureClose={vi.fn()}
      currentTicket={null}
      onOpenTicket={vi.fn()}
      onOpenPlan={vi.fn()}
      target={{ id: "1", key: 1 }}
    />,
  );
  await screen.findByText("In Trash");
  fireEvent.pointerDown(
    screen.getByRole("button", { name: "Document actions" }),
    { button: 0, ctrlKey: false },
  );
  for (const name of [
    "Add tags…",
    "Link a Document…",
    "Create ticket from this",
  ])
    expect(
      (await screen.findByRole("menuitem", { name })).getAttribute(
        "aria-disabled",
      ),
    ).toBe("true");
});

it("offers Browse Documents from an empty Trash", async () => {
  vi.mocked(documents.recent).mockResolvedValue([]);
  vi.mocked(documents.trash).mockResolvedValue([]);
  render(
    <Documents
      active
      capture={false}
      onCaptureClose={vi.fn()}
      currentTicket={null}
      onOpenTicket={vi.fn()}
      onOpenPlan={vi.fn()}
      target={null}
    />,
  );
  await openTrash();
  fireEvent.click(
    await screen.findByRole("button", { name: "Browse Documents" }),
  );
  expect(
    screen.getByRole("radio", { name: "Recent" }).getAttribute("aria-checked"),
  ).toBe("true");
});

it("an empty Documents list offers New Document once, in its header", async () => {
  vi.mocked(documents.recent).mockResolvedValue([]);
  vi.mocked(documents.trash).mockResolvedValue([]);
  const onCapture = vi.fn();
  render(
    <Documents
      active
      capture={false}
      onCapture={onCapture}
      onCaptureClose={vi.fn()}
      currentTicket={null}
      onOpenTicket={vi.fn()}
      onOpenPlan={vi.fn()}
      target={null}
    />,
  );
  await screen.findByText("No recently opened Documents");
  // The header holds New Document, so the empty state adds no second button (P9).
  const create = screen.getAllByRole("button", { name: "New Document" });
  expect(create).toHaveLength(1);
  fireEvent.click(create[0]!);
  expect(onCapture).toHaveBeenCalled();
});

const renderDocuments = (signal?: ReturnType<typeof fakeChangeSignal>) =>
  rtlRender(
    <Documents
      active
      capture={false}
      onCaptureClose={vi.fn()}
      currentTicket={null}
      onOpenTicket={vi.fn()}
      onOpenPlan={vi.fn()}
      target={null}
    />,
    {
      wrapper: ({ children }) => (
        <TestReads {...(signal && { signal })}>{children}</TestReads>
      ),
    },
  );

it("says on each row where the Document belongs and never asks for links per row", async () => {
  const plan = (name: string, archived = false, spec = false) => ({
    id: `plan-${name}`,
    name,
    archived,
    spec,
  });
  const ticket = (reference: string) => ({
    reference,
    title: "Work",
    status: "Todo",
  });
  vi.mocked(documents.recent).mockResolvedValue([
    { id: "a", heading: "Spec doc", plans: [plan("Launch", false, true)] },
    {
      id: "b",
      heading: "Old notes",
      plans: [plan("Old launch", true)],
      tickets: [ticket("T-KQ1")],
    },
    { id: "c", heading: "Brief", tickets: [ticket("T-KQ2"), ticket("T-KQ3")] },
    {
      id: "d",
      heading: "T-KQ4 findings",
      tickets: [ticket("T-KQ4")],
    },
    { id: "e", heading: "Loose", plans: [], tickets: [] },
  ]);
  const { container } = renderDocuments();
  await screen.findByRole("button", { name: "Spec doc" });
  const meta = (title: string) =>
    screen
      .getByRole("button", { name: title })
      .closest("li")
      ?.querySelector(".document-list-meta")?.textContent;
  expect(meta("Spec doc")).toBe("Spec of Launch");
  expect(meta("Old notes")).toBe("Old launch");
  expect(meta("Brief")).toBe("T-KQ2");
  expect(meta("T-KQ4 findings")).toBe("");
  expect(meta("Loose")).toBe("");
  expect(container.textContent).not.toMatch(/Not linked|Loading links/);
  expect(documents.links).not.toHaveBeenCalled();
});

it("joins an update detail's origin to the rest of the meta line with the same dots", async () => {
  vi.mocked(documents.recent).mockImplementation(async (_offset, include) =>
    include
      ? [
          {
            id: "a",
            heading: "Update",
            updated_at: "2026-11-23T23:43:00.000Z",
            plans: [{ id: "p", name: "Launch", archived: false, spec: false }],
            origin_ticket: "T-KQ1",
          },
          { id: "b", heading: "Bare update", origin_ticket: "T-KQ2" },
        ]
      : [],
  );
  renderDocuments();
  fireEvent.pointerDown(
    await screen.findByRole("button", { name: "Display" }),
    {
      button: 0,
      ctrlKey: false,
    },
  );
  fireEvent.click(
    await screen.findByRole("menuitemcheckbox", {
      name: "Show update details",
    }),
  );
  const parts = async (title: string) =>
    [
      ...((await screen.findByRole("button", { name: title }))
        .closest("li")
        ?.querySelector(".document-list-context")?.children ?? []),
    ].map((part) => part.textContent);
  // time, dot, context, dot, "Update details", dot, ticket: one dot between each pair.
  const full = await parts("Update");
  expect(full.slice(1)).toEqual([
    "·",
    "Launch",
    "·",
    "Update details",
    "·",
    "T-KQ1",
  ]);
  // With nothing before it, there is no dot before "Update details".
  expect(await parts("Bare update")).toEqual(["Update details", "·", "T-KQ2"]);
});

it("shows a dot named Not opened yet only on Documents never opened here, and no page icon", async () => {
  vi.mocked(documents.recent).mockResolvedValue([
    { id: "a", heading: "Fresh", opened: false },
    { id: "b", heading: "Read", opened: true },
  ]);
  const { container } = renderDocuments();
  await screen.findByRole("button", { name: "Fresh" });
  const dot = screen.getByRole("img", { name: "Not opened yet" });
  expect(dot.closest("li")).toBe(
    screen.getByRole("button", { name: "Fresh" }).closest("li"),
  );
  expect(screen.getAllByRole("img", { name: "Not opened yet" })).toHaveLength(
    1,
  );
  expect(container.querySelector(".document-list-kind")).toBeNull();
});

it("reads the time on a row as a time of day today and a weekday within the week", async () => {
  const day = 86_400_000;
  vi.mocked(documents.recent).mockResolvedValue([
    { id: "a", heading: "Today", updated_at: new Date().toISOString() },
    {
      id: "b",
      heading: "This week",
      updated_at: new Date(Date.now() - 3 * day).toISOString(),
    },
  ]);
  renderDocuments();
  await screen.findByRole("button", { name: "This week" });
  const timeOf = (title: string) =>
    screen
      .getByRole("button", { name: title })
      .closest("li")
      ?.querySelector("time")?.textContent;
  expect(timeOf("Today")).toMatch(/\d:\d\d/);
  expect(timeOf("This week")).toBe(
    new Date(Date.now() - 3 * day).toLocaleDateString(undefined, {
      weekday: "short",
    }),
  );
});

it("removes the dot from a row once its Document is opened", async () => {
  vi.mocked(documents.recent).mockResolvedValue([
    { id: "a", heading: "Fresh", opened: false },
  ]);
  vi.mocked(documents.open).mockResolvedValue({
    id: "a",
    title: "Fresh",
    body: "text",
    created_at: "now",
    updated_at: "now",
    trashed: false,
  });
  renderDocuments();
  fireEvent.click(await screen.findByRole("button", { name: "Fresh" }));
  await screen.findByText("text");
  expect(screen.queryByRole("img", { name: "Not opened yet" })).toBeNull();
});

it("reaches full hidden Document tag names without adding row Tab stops or closing search", async () => {
  const names = ["design", "qa", "reader", "review-ready", "accessibility"];
  mockIPC((command) =>
    command === "ticket_tag_vocabulary"
      ? {
          groups: [],
          read_only: false,
          tags: names.map((name) => ({
            id: name,
            name,
            group_id: null,
            color: "teal",
            ...(name === "design" && {
              icon: { kind: "builtin", glyph: "pen_tool" },
            }),
          })),
        }
      : undefined,
  );
  vi.mocked(documents.recent).mockResolvedValue([
    {
      id: "d1",
      heading: "Reader layout",
      tags: names,
      updated_at: new Date().toISOString(),
    },
  ]);
  const user = userEvent.setup();
  render(
    <Documents
      active
      capture={false}
      onCaptureClose={vi.fn()}
      currentTicket={null}
      onOpenTicket={vi.fn()}
      onOpenPlan={vi.fn()}
      target={null}
    />,
  );
  const row = await screen.findByRole("button", { name: "Reader layout" });
  const item = screen.getByRole("listitem");
  const icon = await within(item).findByRole("button", { name: "design" });
  const more = within(item).getByRole("button", { name: "Show 2 more tags" });
  expect(
    within(item)
      .getAllByRole("button")
      .filter((button) => button.tabIndex === 0),
  ).toEqual([row]);
  const search = screen.getByRole("button", { name: "Search Documents" });
  await user.click(search);
  row.focus();
  await user.keyboard("{ArrowRight}");
  expect(document.activeElement?.tagName).toBe("TIME");
  await user.keyboard("{ArrowRight}");
  expect(document.activeElement).toBe(icon);
  await user.keyboard("{ArrowRight}{ArrowRight}{ArrowRight}");
  expect(document.activeElement).toBe(more);
  const overflow = screen.getByRole("dialog", { name: "More tags" });
  expect(within(overflow).getByText("review-ready")).toBeTruthy();
  expect(within(overflow).getByText("accessibility")).toBeTruthy();
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("dialog", { name: "More tags" })).toBeNull();
  expect(document.activeElement).toBe(more);
  expect(
    screen.getByRole("searchbox", { name: "Search Documents" }),
  ).toBeTruthy();
  await user.keyboard(
    "{ArrowLeft}{ArrowLeft}{ArrowLeft}{ArrowLeft}{ArrowLeft}",
  );
  expect(document.activeElement).toBe(row);
  await user.click(more);
  expect(screen.getByRole("dialog", { name: "More tags" })).toBeTruthy();
});

const redDocument = { id: "red", heading: "Red note", tags: ["red"] };
const blueDocument = { id: "blue", heading: "Blue note", tags: ["blue"] };
const redReader = {
  id: redDocument.id,
  title: redDocument.heading,
  body: "Red content",
  created_at: "now",
  updated_at: "now",
  trashed: false,
};

function mockLibraryTags() {
  mockIPC((command) =>
    command === "ticket_tag_vocabulary"
      ? {
          groups: [],
          read_only: false,
          tags: ["blue", "red"].map((name) => ({
            id: name,
            name,
            group_id: null,
            color: "teal",
          })),
        }
      : undefined,
  );
}

async function applyTag(name: string) {
  fireEvent.click(
    (
      await screen.findAllByRole("button", {
        name: `Show Documents tagged ${name}`,
      })
    )[0]!,
  );
}

async function switchRedToBlue() {
  fireEvent.click(
    screen.getByRole("button", { name: "Remove tag filter red" }),
  );
  await applyTag("blue");
  await screen.findByRole("button", { name: "Remove tag filter blue" });
}

it("keeps the current tag filter when a delayed Document open finishes", async () => {
  mockLibraryTags();
  vi.mocked(documents.recent).mockImplementation(
    async (_offset, _support, filter) =>
      [redDocument, blueDocument].filter(
        (doc) => !filter || filter.tag_ids?.includes(doc.id),
      ),
  );
  const opening = deferred<typeof redReader>();
  vi.mocked(documents.open).mockReturnValue(opening.promise);
  const { container } = renderDocuments();
  await applyTag("red");
  fireEvent.click(await screen.findByRole("button", { name: "Red note" }));
  await screen.findByText("Opening Document…");
  await switchRedToBlue();
  await screen.findByRole("button", { name: "Blue note" });
  await act(async () => opening.resolve(redReader));
  expect(await screen.findByText("Red content")).toBeTruthy();
  expect(
    within(container.querySelector<HTMLElement>(".documents-list-view")!)
      .getAllByRole("button", { name: /^(Red|Blue) note$/ })
      .map((button) => button.textContent),
  ).toEqual(["Blue note"]);
});

it("keeps the library filter when a saved Document tag fails and is retried", async () => {
  mockLibraryTags();
  let savedTags = ["red"];
  vi.mocked(documents.recent).mockImplementation(
    async (_offset, _support, filter) =>
      [{ ...redDocument, tags: savedTags }, blueDocument].filter(
        (doc) =>
          filter?.tag_ids?.every((tag) => doc.tags.includes(tag)) ?? true,
      ),
  );
  vi.mocked(documents.open).mockResolvedValue(redReader);
  vi.mocked(documents.row).mockImplementation(async () => ({
    ...redDocument,
    tags: savedTags,
  }));
  const write = vi.mocked(documents.setOrdinaryTag);
  write.mockRejectedValueOnce(new Error("The write was interrupted."));
  write.mockImplementation(async () => {
    savedTags = ["red", "blue"];
  });

  const user = userEvent.setup();
  renderDocuments();
  await applyTag("red");
  const filter = await screen.findByRole("button", {
    name: "Remove tag filter red",
  });
  expect(write).not.toHaveBeenCalled();
  await user.click(await screen.findByRole("button", { name: "Red note" }));
  await user.click(await screen.findByRole("button", { name: "Edit tags" }));
  const picker = within(
    await screen.findByRole("dialog", { name: "Edit tags" }),
  );
  const blue = await picker.findByRole("option", { name: "blue" });
  await user.click(blue);

  const retry = await picker.findByRole("button", { name: "Retry" });
  expect(blue.getAttribute("aria-checked")).toBe("false");
  expect(write).toHaveBeenCalledExactlyOnceWith("red", "blue", true);
  expect(filter.isConnected).toBe(true);
  await user.click(retry);
  await waitFor(() => expect(blue.getAttribute("aria-checked")).toBe("true"));
  expect(write.mock.calls).toEqual([
    ["red", "blue", true],
    ["red", "blue", true],
  ]);
  expect(filter.isConnected).toBe(true);
  expect(
    screen.queryByRole("button", { name: "Remove tag filter blue" }),
  ).toBeNull();
});

it("keeps the current Trash filter when a delayed Restore finishes", async () => {
  mockLibraryTags();
  vi.mocked(documents.recent).mockResolvedValue([]);
  let restored = false;
  vi.mocked(documents.trash).mockImplementation(async (_offset, filter) =>
    [redDocument, blueDocument].filter(
      (doc) =>
        (!restored || doc !== redDocument) &&
        (!filter || filter.tag_ids?.includes(doc.id)),
    ),
  );
  const restoring = deferred<typeof redReader>();
  vi.mocked(documents.setTrashed).mockReturnValue(restoring.promise);
  renderDocuments();
  await openTrash();
  await applyTag("red");
  fireEvent.click(
    await screen.findByRole("button", { name: "Restore Red note" }),
  );
  await switchRedToBlue();
  await screen.findByRole("button", { name: "Restore Blue note" });
  await act(async () => {
    restored = true;
    restoring.resolve(redReader);
  });
  expect(
    screen.getByRole("button", { name: "Restore Blue note" }),
  ).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Restore Red note" })).toBeNull();
});

it("holds the order of matching Documents while the filtered navigator has focus", async () => {
  mockLibraryTags();
  const earlier = { id: "earlier", heading: "Earlier draft", tags: ["red"] };
  const newer = { id: "newer", heading: "Newer draft", tags: ["red"] };
  const read = vi.mocked(documents.recent);
  read.mockResolvedValue([newer, earlier]);
  const signal = fakeChangeSignal();
  renderDocuments(signal);
  await applyTag("red");
  const row = await screen.findByRole("button", { name: "Earlier draft" });
  const order = () =>
    screen
      .getAllByRole("button", { name: /^(Earlier|Newer) draft$/ })
      .map((button) => button.textContent);
  act(() => row.focus());
  const refresh = deferred<(typeof earlier)[]>();
  read.mockClear().mockReturnValue(refresh.promise);
  act(() => signal.change());
  await new Promise((resolve) => setTimeout(resolve, 20));
  expect(read).not.toHaveBeenCalled();
  expect(order()).toEqual(["Newer draft", "Earlier draft"]);
  expect(document.activeElement).toBe(row);
  act(() => row.blur());
  await waitFor(() =>
    expect(read).toHaveBeenLastCalledWith(0, false, { tag_ids: ["red"] }),
  );
  await act(async () => refresh.resolve([earlier, newer]));
  expect(order()).toEqual(["Earlier draft", "Newer draft"]);
});

it.each(["recent", "pinned"] as const)(
  "shows the next page of filtered %s Documents while the pointer is in the navigator",
  async (list) => {
    mockLibraryTags();
    const firstPage = Array.from({ length: 50 }, (_, index) => ({
      id: `note-${index + 1}`,
      heading: `Note ${index + 1}`,
      tags: ["red"],
    }));
    const nextPage = deferred<typeof firstPage>();
    vi.mocked(documents.recent).mockResolvedValue([]);
    vi.mocked(documents.pins).mockResolvedValue([]);
    const read = vi.mocked(documents[list === "recent" ? "recent" : "pins"]);
    read.mockImplementation(async (offset) =>
      offset === 0 ? firstPage : nextPage.promise,
    );

    const user = userEvent.setup();
    renderDocuments();
    await applyTag("red");
    expect(
      await screen.findByRole("button", { name: "Remove tag filter red" }),
    ).toBeTruthy();
    await user.click(
      await screen.findByRole("button", {
        name: `Show more ${list} Documents`,
      }),
    );
    expect(read).toHaveBeenCalledWith(
      50,
      ...(list === "recent" ? [false] : []),
      { tag_ids: ["red"] },
    );
    await act(async () =>
      nextPage.resolve([{ id: "note-51", heading: "Note 51", tags: ["red"] }]),
    );
    expect(screen.getByRole("button", { name: "Note 51" })).toBeTruthy();
  },
);

it("restores focus next to the activated occurrence of a grouped Trash row", async () => {
  mockLibraryTags();
  vi.mocked(documents.recent).mockResolvedValue([]);
  let trash = [
    { id: "both", heading: "Both tags", tags: ["blue", "red"] },
    { id: "blue-next", heading: "Blue neighbor", tags: ["blue"] },
    { id: "red-next", heading: "Red neighbor", tags: ["red"] },
  ];
  vi.mocked(documents.trash).mockImplementation(async () => trash);
  vi.mocked(documents.setTrashed).mockImplementation(async (id) => {
    trash = trash.filter((doc) => doc.id !== id);
    return redReader;
  });
  renderDocuments();
  await openTrash();
  const display = screen.getByRole("button", { name: "Display" });
  fireEvent.pointerDown(display, { button: 0, ctrlKey: false });
  fireEvent.click(
    await screen.findByRole("menuitemradio", { name: "Group by tag" }),
  );
  await waitFor(() => expect(document.activeElement).toBe(display));
  const redOptions = screen
    .getByRole("button", { name: /^red/ })
    .closest(".documents-group-block")!;
  const restoreButton = within(redOptions as HTMLElement).getByRole("button", {
    name: "Restore Both tags",
  });
  expect(screen.getAllByRole("button", { name: "Restore Both tags" })[1]).toBe(
    restoreButton,
  );
  act(() => restoreButton.focus());
  fireEvent.click(restoreButton);
  await waitFor(() => {
    expect(
      screen.queryAllByRole("button", { name: "Restore Both tags" }),
    ).toHaveLength(0);
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Restore Red neighbor" }),
    );
  });
});

it("unpins an open Document even when its navigator filter excludes it", async () => {
  mockLibraryTags();
  vi.mocked(documents.recent).mockImplementation(
    async (_offset, _support, filter) =>
      filter ? [blueDocument] : [redDocument, blueDocument],
  );
  vi.mocked(documents.pins).mockImplementation(async (_offset, filter) =>
    filter ? [] : [redDocument],
  );
  let pinned = true;
  vi.mocked(documents.open).mockResolvedValue(redReader);
  vi.mocked(documents.row).mockImplementation(async () => ({
    ...redDocument,
    pinned,
  }));
  vi.mocked(documents.pin).mockImplementation(async (_id, value) => {
    pinned = value;
  });
  renderDocuments();
  fireEvent.click(await screen.findByRole("button", { name: "Red note" }));
  await screen.findByRole("button", { name: "Unpin Document" });
  await applyTag("blue");
  await waitFor(() =>
    expect(documents.pins).toHaveBeenLastCalledWith(0, { tag_ids: ["blue"] }),
  );
  expect(screen.queryByRole("button", { name: "Red note" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Unpin Document" }));
  expect(documents.pin).toHaveBeenCalledWith("red", false);
  await screen.findByRole("button", { name: "Pin Document" });
});

it("keeps document list <ul> children limited to <li> items when row menus mount", async () => {
  vi.mocked(documents.recent).mockResolvedValue([
    { id: "d1", heading: "Context" },
  ]);
  vi.mocked(documents.pins).mockResolvedValue([]);
  vi.mocked(documents.row).mockResolvedValue({
    id: "d1",
    heading: "Context",
    plans: [],
    tickets: [],
    tags: [],
  });
  renderDocuments();
  await screen.findByRole("button", { name: "Context" });
  const list = screen.getByRole("button", { name: "Context" }).closest("ul")!;
  expect([...list.children].every((child) => child.tagName === "LI")).toBe(
    true,
  );
});

it("draws no row again for being hidden and shown, and two for an arrow key", async () => {
  mockIPC((command) =>
    command === "ticket_tag_vocabulary"
      ? { groups: [], read_only: false, tags: [] }
      : undefined,
  );
  vi.mocked(documents.recent).mockResolvedValue(
    ["One", "Two", "Three"].map((heading) => ({ id: heading, heading })),
  );
  const page = (active: boolean) => (
    <Documents
      active={active}
      capture={false}
      onCaptureClose={vi.fn()}
      currentTicket={null}
      onOpenTicket={vi.fn()}
      onOpenPlan={vi.fn()}
      target={null}
    />
  );
  const { rerender } = render(page(true));
  const first = await screen.findByRole("button", { name: "One" });
  drawn.rows.length = 0;
  rerender(page(false));
  rerender(page(true));
  expect(drawn.rows).toEqual([]);
  act(() => first.focus());
  drawn.rows.length = 0;
  fireEvent.keyDown(first, { key: "ArrowDown" });
  expect(drawn.rows.sort()).toEqual(["One", "Two"]);
});

it("keeps the open Document and its unsaved edit on hide and show without redrawing unchanged rows", async () => {
  mockIPC((command) =>
    command === "ticket_tag_vocabulary"
      ? { groups: [], read_only: false, tags: [] }
      : undefined,
  );
  vi.mocked(documents.recent).mockResolvedValue(
    ["One", "Two", "Three"].map((heading) => ({ id: heading, heading })),
  );
  vi.mocked(documents.open).mockResolvedValue({
    id: "One",
    title: "One",
    body: "Original body",
    created_at: "now",
    updated_at: "now",
    trashed: false,
  });
  vi.mocked(documents.row).mockResolvedValue({
    id: "One",
    heading: "One",
    plans: [],
    tickets: [],
    tags: [],
  });
  const page = (active: boolean) => (
    <Documents
      active={active}
      capture={false}
      onCaptureClose={vi.fn()}
      currentTicket={null}
      onOpenTicket={vi.fn()}
      onOpenPlan={vi.fn()}
      target={null}
    />
  );
  const { rerender } = render(page(true));
  fireEvent.click(await screen.findByRole("button", { name: "One" }));
  await screen.findByRole("heading", { name: "One" });
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  const title = screen.getByRole<HTMLTextAreaElement>("textbox", {
    name: "Title",
  });
  fireEvent.change(title, { target: { value: "Unsaved edit" } });

  drawn.rows.length = 0;
  rerender(page(false));
  rerender(page(true));
  expect(drawn.rows).toEqual([]);
  expect(screen.getByRole("textbox", { name: "Title" })).toBe(title);
  expect(title.value).toBe("Unsaved edit");
  expect(documents.save).not.toHaveBeenCalled();
});
