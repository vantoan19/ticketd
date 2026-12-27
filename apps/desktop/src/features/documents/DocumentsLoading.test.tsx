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
import { documents, type CurrentWork, type DocumentSummary } from "./api";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";

import type { ReactElement } from "react";
import { TestReads } from "@/lib/workspace-reads/testing";

const render = (ui: ReactElement) => rtlRender(ui);

vi.mock("./api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./api")>()),
  documents: {
    links: vi.fn().mockResolvedValue([[], []]),
    currentWork: vi.fn(),
    finished: vi.fn(),
    unlinked: vi.fn(),
    byTitle: vi.fn(),
    all: vi.fn(),
    recent: vi.fn(),
    trash: vi.fn(),
    pins: vi.fn().mockResolvedValue([]),
    tags: vi.fn().mockResolvedValue([]),
    search: vi.fn(),
    pin: vi.fn(),
    tag: vi.fn(),
    open: vi.fn(),
    show: vi.fn(),
    setTrashed: vi.fn(),
    save: vi.fn(),
  },
}));
vi.mock("@/features/markdown/LazyMarkdownEditor", () => ({
  LazyMarkdownEditor: ({ value }: { value: string }) => <p>{value}</p>,
}));

const row = (id: string, heading: string): DocumentSummary => ({
  id,
  heading,
});
const emptyWork: CurrentWork = {
  groups: [],
  finished: 0,
  unlinked: 0,
  trashed: 0,
};
/** A read the test settles by hand, to land answers out of order. */
const later = <T,>() => {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((yes, no) => {
    resolve = yes;
    reject = no;
  });
  return { promise, resolve, reject };
};
const preferences = (more: Record<string, unknown>) =>
  localStorage.setItem("ticketd.preferences", JSON.stringify(more));

beforeEach(() => {
  localStorage.clear();
  vi.mocked(documents.currentWork).mockResolvedValue(emptyWork);
  vi.mocked(documents.finished).mockResolvedValue([]);
  vi.mocked(documents.unlinked).mockResolvedValue([]);
  vi.mocked(documents.byTitle).mockResolvedValue([]);
  vi.mocked(documents.all).mockResolvedValue([]);
  vi.mocked(documents.recent).mockResolvedValue([]);
  vi.mocked(documents.trash).mockResolvedValue([]);
  vi.mocked(documents.pins).mockResolvedValue([]);
});
afterEach(() => {
  vi.useRealTimers();
  cleanup();
  vi.clearAllMocks();
});

const renderDocuments = (signal = fakeChangeSignal()) => ({
  signal,
  ...render(
    <TestReads signal={signal}>
      <Documents
        active
        capture={false}
        onCaptureClose={vi.fn()}
        currentTicket={null}
        onOpenTicket={vi.fn()}
        onOpenPlan={vi.fn()}
        target={null}
      />
    </TestReads>,
  ),
});
const openMenu = () =>
  fireEvent.pointerDown(screen.getByRole("button", { name: "Display" }), {
    button: 0,
    ctrlKey: false,
  });
const toggleUpdateDetails = async () => {
  openMenu();
  fireEvent.click(
    await screen.findByRole("menuitemcheckbox", {
      name: "Show update details",
    }),
  );
};

it("gives Recent's Tab stop to a row that is shown when its first Document also sits in a Current work group", async () => {
  preferences({ documentsView: "recent" });
  vi.mocked(documents.recent).mockResolvedValue([row("r1", "Checkout spec")]);
  vi.mocked(documents.currentWork).mockResolvedValue({
    ...emptyWork,
    groups: [
      {
        plan: { id: "p1", name: "Checkout" },
        documents: [row("r1", "Checkout spec")],
      },
    ],
  });
  renderDocuments();
  const shown = await screen.findByRole("button", { name: "Checkout spec" });
  await waitFor(() => expect(documents.currentWork).toHaveBeenCalled());
  expect(shown.tabIndex).toBe(0);
});

it("keeps Recent and Pinned when Current work cannot be read, and offers Retry", async () => {
  preferences({ documentsView: "recent" });
  vi.mocked(documents.recent).mockResolvedValue([row("r1", "Recent note")]);
  vi.mocked(documents.pins).mockResolvedValue([row("p1", "Pinned note")]);
  vi.mocked(documents.currentWork).mockRejectedValueOnce(new Error("busy"));
  renderDocuments();
  expect(
    await screen.findByRole("button", { name: "Recent note" }),
  ).toBeTruthy();
  expect(screen.getByRole("button", { name: "Pinned note" })).toBeTruthy();
  fireEvent.click(await screen.findByRole("button", { name: "Retry" }));
  await waitFor(() => expect(documents.currentWork).toHaveBeenCalledTimes(2));
});

it.each(["recent", "pins"] as const)(
  "offers Retry and recovers when %s cannot be read on initial load",
  async (failing) => {
    preferences({ documentsView: "recent" });
    vi.mocked(documents.recent).mockResolvedValue([row("r1", "Recent note")]);
    vi.mocked(documents.pins).mockResolvedValue([row("p1", "Pinned note")]);
    vi.mocked(documents[failing]).mockRejectedValueOnce(new Error("busy"));
    renderDocuments();
    const retry = await screen.findByRole("button", { name: "Retry" });
    expect(screen.queryByText("Loading Documents…")).toBeNull();
    fireEvent.click(retry);
    expect(
      await screen.findByRole("button", { name: "Recent note" }),
    ).toBeTruthy();
    expect(screen.getByRole("button", { name: "Pinned note" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
  },
);

it.each(["recent", "pins"] as const)(
  "keeps loaded rows intact when %s fails on refresh, and recovers on Retry",
  async (failing) => {
    preferences({ documentsView: "recent" });
    vi.mocked(documents.recent).mockResolvedValue([row("r1", "Recent note")]);
    vi.mocked(documents.pins).mockResolvedValue([row("p1", "Pinned note")]);
    const { signal } = renderDocuments();
    expect(
      await screen.findByRole("button", { name: "Recent note" }),
    ).toBeTruthy();
    expect(screen.getByRole("button", { name: "Pinned note" })).toBeTruthy();

    vi.mocked(documents[failing]).mockRejectedValueOnce(new Error("busy"));
    vi.mocked(documents[failing]).mockResolvedValueOnce([
      row("r2", "Recovered note"),
    ]);
    act(() => signal.change());

    const retry = await screen.findByRole("button", { name: "Retry" });
    expect(screen.getByRole("button", { name: "Recent note" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Pinned note" })).toBeTruthy();

    fireEvent.click(retry);
    expect(
      await screen.findByRole("button", { name: "Recovered note" }),
    ).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
  },
);

it("ignores a sorted list that answers after the sort changed", async () => {
  preferences({ documentsView: "recent", documentsSort: "updated" });
  const slow = later<DocumentSummary[]>();
  vi.mocked(documents.all).mockReturnValue(slow.promise);
  vi.mocked(documents.byTitle).mockResolvedValue([row("t", "By title")]);
  renderDocuments();
  await waitFor(() => expect(documents.all).toHaveBeenCalled());
  openMenu();
  fireEvent.click(await screen.findByRole("menuitemradio", { name: "Title" }));
  await screen.findByRole("button", { name: "By title" });
  slow.resolve([row("u", "By update")]);
  await new Promise((resolve) => setTimeout(resolve, 20));
  expect(screen.queryByRole("button", { name: "By update" })).toBeNull();
  expect(screen.getByRole("button", { name: "By title" })).toBeTruthy();
});

it("ignores a fold that answers after Show update details changed", async () => {
  preferences({ documentGroups: { finished: true } });
  vi.mocked(documents.currentWork).mockResolvedValue({
    ...emptyWork,
    finished: 2,
  });
  const slow = later<DocumentSummary[]>();
  vi.mocked(documents.finished).mockImplementation((_offset, support) =>
    support ? Promise.resolve([row("n", "With details")]) : slow.promise,
  );
  renderDocuments();
  await waitFor(() =>
    expect(documents.finished).toHaveBeenCalledWith(0, false, undefined),
  );
  await toggleUpdateDetails();
  await screen.findByRole("button", { name: "With details" });
  slow.resolve([row("o", "Without details")]);
  await new Promise((resolve) => setTimeout(resolve, 20));
  expect(screen.queryByRole("button", { name: "Without details" })).toBeNull();
  expect(screen.getByRole("button", { name: "With details" })).toBeTruthy();
});

it("keeps a failed fold's own error and Retry when the other fold loads", async () => {
  preferences({ documentGroups: { finished: true, unlinked: true } });
  vi.mocked(documents.currentWork).mockResolvedValue({
    ...emptyWork,
    finished: 1,
    unlinked: 1,
  });
  vi.mocked(documents.finished).mockRejectedValueOnce(new Error("busy"));
  vi.mocked(documents.finished).mockResolvedValue([row("f", "Shipped notes")]);
  vi.mocked(documents.unlinked).mockResolvedValue([row("u", "Loose notes")]);
  renderDocuments();
  await screen.findByRole("button", { name: "Loose notes" });
  const finished = screen
    .getByRole("button", { name: /^Finished work/ })
    .closest(".documents-group-block") as HTMLElement;
  expect(within(finished).queryByText("Loading Documents…")).toBeNull();
  fireEvent.click(within(finished).getByRole("button", { name: "Retry" }));
  await within(finished).findByRole("button", { name: "Shipped notes" });
  expect(documents.unlinked).toHaveBeenCalledTimes(1);
});

it("keeps previously loaded rows and a Tab stop on a shown item when a fold's refresh fails under the focused row", async () => {
  preferences({ documentGroups: { finished: true } });
  vi.mocked(documents.currentWork).mockResolvedValue({
    ...emptyWork,
    finished: 1,
  });
  const refresh = later<DocumentSummary[]>();
  vi.mocked(documents.finished)
    .mockResolvedValueOnce([row("f", "Shipped notes")])
    .mockReturnValue(refresh.promise);
  const { signal } = renderDocuments();
  const shipped = await screen.findByRole("button", { name: "Shipped notes" });
  act(() => signal.change());
  await waitFor(() => expect(documents.finished).toHaveBeenCalledTimes(2));
  act(() => shipped.focus());
  await act(async () => {
    refresh.reject(new Error("busy"));
  });
  const fold = screen
    .getByRole("button", { name: /^Finished work/ })
    .closest(".documents-group-block") as HTMLElement;
  await within(fold).findByRole("button", { name: "Retry" });
  expect(screen.getByRole("button", { name: "Shipped notes" })).toBeTruthy();
  expect(shipped.tabIndex).toBe(0);
  const stops = screen
    .getAllByRole("button")
    .filter((button) => button.getAttribute("tabindex") === "0");
  expect(stops).toHaveLength(1);
});

it("keeps Unlinked rows on screen and offers Retry when a refresh fails", async () => {
  preferences({ documentGroups: { unlinked: true } });
  vi.mocked(documents.currentWork).mockResolvedValue({
    ...emptyWork,
    unlinked: 1,
  });
  const refresh = later<DocumentSummary[]>();
  vi.mocked(documents.unlinked)
    .mockResolvedValueOnce([row("u", "Loose notes")])
    .mockReturnValue(refresh.promise);
  const { signal } = renderDocuments();
  await screen.findByRole("button", { name: "Loose notes" });
  act(() => signal.change());
  await waitFor(() => expect(documents.unlinked).toHaveBeenCalledTimes(2));
  await act(async () => {
    refresh.reject(new Error("busy"));
  });
  const fold = screen
    .getByRole("button", { name: /^No Plan or ticket/ })
    .closest(".documents-group-block") as HTMLElement;
  await within(fold).findByRole("button", { name: "Retry" });
  expect(screen.getByRole("button", { name: "Loose notes" })).toBeTruthy();
});

it("keeps one Tab stop when a focused Document also enters Finished work", async () => {
  preferences({ documentGroups: { finished: false } });
  const moving = row("moving", "Release notes");
  const shipped = row("shipped", "Shipped notes");
  vi.mocked(documents.currentWork).mockResolvedValueOnce({
    ...emptyWork,
    groups: [{ plan: null, documents: [moving] }],
    finished: 1,
  });
  const { container, signal } = renderDocuments();
  const currentRow = await screen.findByRole("button", {
    name: moving.heading,
  });
  fireEvent.pointerEnter(
    container.querySelector(".documents-list-body") as Element,
  );
  act(() => currentRow.focus());

  vi.mocked(documents.currentWork).mockResolvedValue({
    ...emptyWork,
    finished: 2,
  });
  vi.mocked(documents.finished).mockResolvedValue([moving, shipped]);
  act(() => signal.change());

  fireEvent.keyDown(currentRow, { key: "ArrowDown" });
  const finished = screen.getByRole("button", { name: /^Finished work/ });
  expect(document.activeElement).toBe(finished);
  fireEvent.click(finished);
  await screen.findByRole("button", { name: shipped.heading });
  act(() => currentRow.focus());

  const movingRows = () =>
    screen.getAllByRole("button", { name: moving.heading });
  expect(movingRows()).toHaveLength(2);
  const copies = movingRows();
  expect(copies.map((copy) => copy.tabIndex)).toEqual([0, -1]);

  fireEvent.keyDown(currentRow, { key: "ArrowDown" });
  expect(document.activeElement).toBe(finished);
  fireEvent.keyDown(finished, { key: "ArrowDown" });
  expect(document.activeElement).toBe(copies[1]);
  expect(copies.map((copy) => copy.tabIndex)).toEqual([0, -1]);
});

it("applies Show update details at once while the pointer rests on the list", async () => {
  preferences({ documentsView: "recent" });
  vi.mocked(documents.recent).mockImplementation(async (_offset, support) =>
    support
      ? [row("r1", "Checkout spec"), row("r2", "Update detail")]
      : [row("r1", "Checkout spec")],
  );
  const { container } = renderDocuments();
  await screen.findByRole("button", { name: "Checkout spec" });
  fireEvent.pointerEnter(
    container.querySelector(".documents-list-body") as Element,
  );
  await toggleUpdateDetails();
  expect(
    await screen.findByRole("button", { name: "Update detail" }),
  ).toBeTruthy();
});

it("still holds back a background refresh while the pointer rests on the list", async () => {
  preferences({ documentsView: "recent" });
  let calls = 0;
  vi.mocked(documents.recent).mockImplementation(async () =>
    calls++ === 0 ? [row("r1", "Checkout spec")] : [row("r2", "Moved row")],
  );
  const { container, signal } = renderDocuments();
  await screen.findByRole("button", { name: "Checkout spec" });
  const list = container.querySelector(".documents-list-body") as Element;
  fireEvent.pointerEnter(list);
  // A change elsewhere in the Workspace refreshes the list in the background.
  act(() => signal.change());
  await new Promise((resolve) => setTimeout(resolve, 20));
  expect(screen.queryByRole("button", { name: "Moved row" })).toBeNull();
  fireEvent.pointerLeave(list);
  expect(await screen.findByRole("button", { name: "Moved row" })).toBeTruthy();
});

it("shows each failing list's own Retry and never clears it when another list succeeds", async () => {
  preferences({ documentsView: "recent" });
  vi.mocked(documents.recent).mockRejectedValue(new Error("recent down"));
  vi.mocked(documents.pins)
    .mockResolvedValueOnce([row("p1", "Pinned one")])
    .mockResolvedValue([row("p2", "Pinned two")]);
  const { signal } = renderDocuments();
  await screen.findByRole("button", { name: "Pinned one" });
  await screen.findByText(/Couldn't load Recent Documents/);
  expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy();

  act(() => signal.change());
  await screen.findByRole("button", { name: "Pinned two" });
  expect(screen.getByText(/Couldn't load Recent Documents/)).toBeTruthy();
  expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy();
});

it("keeps Trash rows on screen with Retry when a refresh fails", async () => {
  vi.mocked(documents.trash)
    .mockResolvedValueOnce([row("t1", "Old draft")])
    .mockRejectedValueOnce(new Error("trash failed"))
    .mockResolvedValue([row("t1", "Old draft"), row("t2", "Older draft")]);
  const { signal } = renderDocuments();
  openMenu();
  fireEvent.click(await screen.findByRole("menuitem", { name: /^Trash/ }));
  await screen.findByRole("button", { name: "Old draft" });
  act(() => (document.activeElement as HTMLElement | null)?.blur());

  act(() => signal.change());
  await screen.findByText(/Couldn't load Trash/);
  expect(screen.getByRole("button", { name: "Old draft" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await screen.findByRole("button", { name: "Older draft" });
});

it("keeps existing search results while typing a refinement without flashing Searching Documents", async () => {
  vi.useFakeTimers();
  const next = later<{ id: string; heading: string; snippet: string }[]>();
  vi.mocked(documents.search)
    .mockResolvedValueOnce([
      { id: "s1", heading: "Sync spec", snippet: "match" },
    ])
    .mockReturnValue(next.promise);
  renderDocuments();
  await act(async () => {
    await Promise.resolve();
  });

  fireEvent.click(screen.getByRole("button", { name: "Search Documents" }));
  const box = screen.getByRole("searchbox", { name: "Search Documents" });
  fireEvent.change(box, { target: { value: "sync" } });
  await act(async () => {
    await Promise.resolve();
  });
  expect(screen.getByRole("button", { name: "Sync spec" })).toBeTruthy();

  fireEvent.change(box, { target: { value: "sync plan" } });
  act(() => vi.advanceTimersByTime(350));
  expect(screen.queryByText("Searching Documents…")).toBeNull();
  expect(screen.getByRole("button", { name: "Sync spec" })).toBeTruthy();

  await act(async () => {
    next.resolve([{ id: "s2", heading: "Sync plan", snippet: "match two" }]);
  });
  expect(screen.getByRole("button", { name: "Sync plan" })).toBeTruthy();
});

it("waits 300 ms before showing Documents loading or search status and withholds empty states until settled", async () => {
  vi.useFakeTimers();
  const work = later<CurrentWork>();
  vi.mocked(documents.currentWork).mockReturnValue(work.promise);
  renderDocuments();

  act(() => vi.advanceTimersByTime(299));
  expect(screen.queryByText("Loading Documents…")).toBeNull();
  expect(screen.queryByText("No Documents yet")).toBeNull();

  act(() => vi.advanceTimersByTime(1));
  expect(screen.getByText("Loading Documents…")).toBeTruthy();

  await act(async () => {
    work.resolve(emptyWork);
  });
  expect(screen.queryByText("Loading Documents…")).toBeNull();
  expect(screen.getByText("No Documents yet")).toBeTruthy();

  const search = later<{ id: string; heading: string; snippet: string }[]>();
  vi.mocked(documents.search).mockReturnValue(search.promise);
  fireEvent.click(screen.getByRole("button", { name: "Search Documents" }));
  fireEvent.change(
    screen.getByRole("searchbox", { name: "Search Documents" }),
    {
      target: { value: "sync" },
    },
  );

  act(() => vi.advanceTimersByTime(299));
  expect(screen.queryByText("Searching Documents…")).toBeNull();
  expect(screen.queryByText(/No Documents match/)).toBeNull();

  act(() => vi.advanceTimersByTime(1));
  expect(screen.getByText("Searching Documents…")).toBeTruthy();

  await act(async () => {
    search.resolve([]);
  });
  expect(screen.queryByText("Searching Documents…")).toBeNull();
  expect(screen.getByText(/No Documents match/)).toBeTruthy();
});
