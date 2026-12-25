// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render as rtlRender,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import userEvent from "@testing-library/user-event";
import { Documents } from "./Documents";
import { documents } from "./api";

import type { ReactElement } from "react";
import { TestReads } from "@/lib/workspace-reads/testing";

const render = (ui: ReactElement) => rtlRender(ui, { wrapper: TestReads });
Element.prototype.scrollIntoView ??= () => {};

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
    recent: vi.fn().mockResolvedValue([]),
    trash: vi.fn(),
    pins: vi.fn().mockResolvedValue([]),
    tags: vi.fn().mockResolvedValue([]),
    search: vi.fn(),
    pin: vi.fn(),
    tag: vi.fn(),
    open: vi.fn(),
    show: vi.fn(),
    version: vi.fn().mockResolvedValue(["now", false]),
    setTrashed: vi.fn(),
    save: vi.fn(),
  },
}));
vi.mock("@/features/markdown/LazyMarkdownEditor", () => ({
  LazyMarkdownEditor: ({ value }: { value: string }) => <p>{value}</p>,
}));

// The core ranks by relevance, so a body-only match can come before a title match.
const results = [
  {
    id: "body-1",
    heading: "Harness plug-ins live QA",
    snippet: "…records the intermittent attachment preview error during Undo.",
  },
  {
    id: "title-1",
    heading: "Attachment review UI design",
    snippet: "Attachment review UI design",
    updated_at: "2026-11-23T23:43:00.000Z",
  },
  {
    id: "body-2",
    heading: "Fast CI: results",
    snippet: "…the Windows attachment snapshot race, filed as a bug.",
  },
  {
    id: "title-2",
    heading: "Chat attachments spec",
    snippet: "Spec of Chat attachments, written first.",
  },
];

const renderSearch = async (query = "attachment") => {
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
  fireEvent.click(
    await screen.findByRole("button", { name: "Search Documents" }),
  );
  fireEvent.change(
    screen.getByRole("searchbox", { name: "Search Documents" }),
    { target: { value: query } },
  );
  await screen.findAllByRole("heading", { name: /^(Titles|Inside Documents)/ });
};

beforeEach(() => {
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
  vi.mocked(documents.search).mockResolvedValue(results);
});
afterEach(() => {
  cleanup();
  clearMocks();
  vi.clearAllMocks();
  vi.unstubAllGlobals();
});

it("lists title matches first, then the body-only matches, each group with its count", async () => {
  await renderSearch();
  const titles = screen.getByRole("heading", { name: /^Titles/ });
  const inside = screen.getByRole("heading", { name: /^Inside Documents/ });
  expect(titles.textContent).toMatch(/Titles\s*2$/);
  expect(inside.textContent).toMatch(/Inside Documents\s*2$/);
  expect(titles.compareDocumentPosition(inside)).toBe(
    Node.DOCUMENT_POSITION_FOLLOWING,
  );
  const rows = screen
    .getAllByRole("button")
    .map((button) => button.getAttribute("data-document-row"))
    .filter(Boolean);
  // The relative order the core gave is kept inside a group.
  expect(rows).toEqual(["title-1", "title-2", "body-1", "body-2"]);
});

it("shows the passage under a body-only match and none under a title match", async () => {
  await renderSearch();
  const titles = within(screen.getByRole("region", { name: "Titles" }));
  const inside = within(
    screen.getByRole("region", { name: "Inside Documents" }),
  );
  expect(titles.queryByText(/written first/)).toBeNull();
  expect(
    inside.getByText(/intermittent .*preview error during Undo/).tagName,
  ).toBe("P");
  expect(inside.getByText(/Windows .*snapshot race/)).toBeTruthy();
});

it("keeps the unread dot, time and context of a row that shows a passage", async () => {
  vi.mocked(documents.search).mockResolvedValue([
    {
      id: "body-1",
      heading: "Harness plug-ins live QA",
      snippet:
        "…records the intermittent attachment preview error during Undo.",
      updated_at: "2026-11-23T23:43:00.000Z",
      opened: false,
      plans: [
        { id: "p1", name: "Harness plug-ins", archived: false, spec: false },
      ],
    },
  ]);
  await renderSearch();
  const row = within(
    screen.getByRole("region", { name: "Inside Documents" }),
  ).getByRole("button", { name: "Harness plug-ins live QA" });
  const item = row.closest("li") as HTMLElement;
  // The dot comes before the passage, where it can be seen.
  const dot = within(item).getByRole("img", { name: "Not opened yet" });
  const passage = within(item).getByText(/intermittent/);
  expect(passage.contains(dot)).toBe(true);
  // The time and context are the row's description, so a screen reader still gets them.
  const described = document.getElementById(
    row.getAttribute("aria-describedby") ?? "",
  );
  expect(described?.textContent).toContain("Harness plug-ins");
  expect(described?.querySelector("time")).not.toBeNull();
});

it("shows the normal meta line on a search row that has no passage", async () => {
  vi.mocked(documents.search).mockResolvedValue([
    {
      id: "part-1",
      heading: "Attachment spec",
      snippet: "Attachment spec",
      updated_at: "2026-11-23T23:43:00.000Z",
      opened: false,
      plans: [
        { id: "p1", name: "Chat attachments", archived: false, spec: true },
      ],
    },
  ]);
  await renderSearch("attachment review");
  const row = within(
    screen.getByRole("region", { name: "Inside Documents" }),
  ).getByRole("button", { name: "Attachment spec" });
  const meta = (row.closest("li") as HTMLElement).querySelector(
    ".document-list-meta",
  ) as HTMLElement;
  expect(meta.textContent).toContain("Spec of Chat attachments");
  expect(
    within(meta).getByRole("img", { name: "Not opened yet" }),
  ).toBeTruthy();
  expect(row.hasAttribute("aria-describedby")).toBe(false);
});

it("marks the query in titles and passages", async () => {
  await renderSearch("Attachment");
  const titles = within(screen.getByRole("region", { name: "Titles" }));
  const first = titles.getByRole("button", {
    name: "Attachment review UI design",
  });
  expect(within(first).getByText("Attachment").tagName).toBe("MARK");
  const second = titles.getByRole("button", { name: "Chat attachments spec" });
  expect(within(second).getByText("attachment").tagName).toBe("MARK");
  const inside = within(
    screen.getByRole("region", { name: "Inside Documents" }),
  );
  const marks = inside.getAllByText("attachment");
  expect(marks.map((mark) => mark.tagName)).toEqual(["MARK", "MARK"]);
});

it("Escape from an open search result returns to its row and keeps the query", async () => {
  const user = userEvent.setup();
  vi.mocked(documents.open).mockResolvedValue({
    id: "title-1",
    title: "Attachment review UI design",
    body: "Review the attachments.",
    created_at: "now",
    updated_at: "now",
    trashed: false,
  });
  await renderSearch();
  const result = screen.getByRole("button", {
    name: "Attachment review UI design",
  });
  result.focus();
  await user.keyboard("{Enter}");
  await screen.findByRole("heading", { name: "Attachment review UI design" });
  await user.keyboard("{Escape}");
  await waitFor(() =>
    expect(
      screen.queryByRole("heading", { name: "Attachment review UI design" }),
    ).toBeNull(),
  );
  expect(
    screen.getByRole("searchbox", { name: "Search Documents" }),
  ).toHaveProperty("value", "attachment");
  expect(document.activeElement).toBe(result);
});

it("shows the total in the search field and announces the groups", async () => {
  await renderSearch();
  const field = screen
    .getByRole("searchbox", { name: "Search Documents" })
    .closest("[data-slot='search-input']") as HTMLElement;
  expect(within(field).getByText("4")).toBeTruthy();
  expect(screen.getByRole("status").textContent).toBe(
    "4 results: 2 in titles, 2 inside Documents",
  );
});

it("keeps one roving order down both groups", async () => {
  await renderSearch();
  const row = (id: string) =>
    document.querySelector<HTMLElement>(`[data-document-row="${id}"]`)!;
  expect(row("title-1").tabIndex).toBe(0);
  row("title-1").focus();
  fireEvent.keyDown(row("title-1"), { key: "ArrowDown" });
  expect(document.activeElement).toBe(row("title-2"));
  fireEvent.keyDown(row("title-2"), { key: "ArrowDown" });
  expect(document.activeElement).toBe(row("body-1"));
  fireEvent.keyDown(row("body-1"), { key: "End" });
  expect(document.activeElement).toBe(row("body-2"));
});

it("reads every word of the query: a title holding all of them is a title match", async () => {
  await renderSearch("chat attach");
  const titles = within(screen.getByRole("region", { name: "Titles" }));
  const row = titles.getByRole("button", { name: "Chat attachments spec" });
  expect(
    within(row)
      .getAllByText(/^(chat|attach)$/i)
      .map((mark) => mark.tagName),
  ).toEqual(["MARK", "MARK"]);
  expect(
    titles.queryByRole("button", { name: /Attachment review/ }),
  ).toBeNull();
});

it("leaves out the Titles group when no title matches", async () => {
  vi.mocked(documents.search).mockResolvedValue(
    results.filter((doc) => doc.id.startsWith("body")),
  );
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
  fireEvent.click(
    await screen.findByRole("button", { name: "Search Documents" }),
  );
  fireEvent.change(
    screen.getByRole("searchbox", { name: "Search Documents" }),
    { target: { value: "attachment" } },
  );
  await screen.findByRole("heading", { name: /^Inside Documents/ });
  expect(screen.queryByRole("heading", { name: /^Titles/ })).toBeNull();
});

it("filters the current browse scope when a row tag is clicked", async () => {
  vi.mocked(documents.recent).mockResolvedValue([
    { id: "t1", heading: "Tagged", tags: ["spec"] },
  ]);
  vi.mocked(documents.search).mockResolvedValue([
    { id: "t1", heading: "Tagged", snippet: "Body text", tags: ["spec"] },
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
  fireEvent.click(
    await screen.findByRole("button", { name: "Show Documents tagged spec" }),
  );
  await screen.findByRole("button", { name: "Remove tag filter spec" });
  await waitFor(() =>
    expect(documents.recent).toHaveBeenLastCalledWith(0, false, {
      tags: ["spec"],
    }),
  );
  expect(screen.queryByRole("region", { name: "Search results" })).toBeNull();
  expect(screen.queryByRole("heading", { name: /^Titles/ })).toBeNull();
  expect(
    screen.queryByRole("heading", { name: /^Inside Documents/ }),
  ).toBeNull();
  expect(document.querySelector("mark")).toBeNull();
});

it("starts the results at the top, wherever the list had been scrolled", async () => {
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
  const list = document.querySelector(".documents-list-body") as HTMLElement;
  list.scrollTop = 584;
  fireEvent.click(
    await screen.findByRole("button", { name: "Search Documents" }),
  );
  fireEvent.change(
    screen.getByRole("searchbox", { name: "Search Documents" }),
    { target: { value: "attachment" } },
  );
  await screen.findAllByRole("heading", { name: /^(Titles|Inside Documents)/ });
  expect(list.scrollTop).toBe(0);
});

it("gives the field the whole header while searching", async () => {
  await renderSearch();
  const head = document.querySelector(".documents-list-head") as HTMLElement;
  expect(
    within(head).queryByRole("button", { name: "New Document" }),
  ).toBeNull();
  expect(within(head).queryByRole("button", { name: "More" })).toBeNull();
  expect(
    within(head).getByRole("searchbox", { name: "Search Documents" }),
  ).toBeTruthy();
});

it("offers Show update details when only update details match", async () => {
  vi.mocked(documents.search).mockImplementation(async (_q, _f, _o, include) =>
    include ? results : [],
  );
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
  fireEvent.click(
    await screen.findByRole("button", { name: "Search Documents" }),
  );
  fireEvent.change(
    screen.getByRole("searchbox", { name: "Search Documents" }),
    { target: { value: "attachment" } },
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "Show update details" }),
  );
  await screen.findAllByRole("heading", { name: /^(Titles|Inside Documents)/ });
});

it("combines search with multiple group choices and counts each grouped Document once", async () => {
  const user = userEvent.setup();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  mockIPC((command) => {
    if (command === "ticket_tag_vocabulary")
      return {
        groups: [{ id: "kind", name: "Document kind", scope: ["documents"] }],
        tags: [
          { id: "spec", name: "spec", group_id: "kind" },
          { id: "review", name: "review", group_id: null },
        ],
        read_only: false,
      };
    throw new Error(`Unexpected command ${command}`);
  });
  vi.mocked(documents.search).mockImplementation(
    async (_query, _tag, _offset, _support, filter) =>
      filter?.tag_groups?.[0]?.include_empty
        ? [
            {
              id: "spec-note",
              heading: "Attachment spec",
              tags: ["spec", "review"],
            },
            {
              id: "follow-up",
              heading: "Follow-up",
              tags: ["review"],
              snippet: "An attachment body match.",
            },
          ]
        : results,
  );
  await renderSearch();
  const trigger = screen.getByRole("button", { name: "Filters" });
  trigger.focus();
  await user.keyboard("{Enter}");
  const filters = await screen.findByRole("dialog", { name: "Filters" });
  await within(filters).findByRole("option", { name: "Document kind" });
  await user.keyboard("{Enter}");
  await within(filters).findByRole("option", { name: "spec" });
  await waitFor(() =>
    expect(document.activeElement?.hasAttribute("cmdk-root")).toBe(true),
  );
  await user.keyboard("{Enter}");
  await user.click(
    within(filters).getByRole("option", { name: "No document kind" }),
  );
  await user.keyboard("{Escape}");
  await waitFor(() => expect(document.activeElement).toBe(trigger));
  expect(
    screen.getByRole("searchbox", { name: "Search Documents" }),
  ).toHaveProperty("value", "attachment");
  expect(screen.getByText("spec or No document kind")).toBeTruthy();
  fireEvent.pointerDown(screen.getByRole("button", { name: "Display" }), {
    button: 0,
    ctrlKey: false,
  });
  await user.click(
    await screen.findByRole("menuitemradio", { name: "Group by tag" }),
  );
  const grouped = await screen.findByRole("region", {
    name: "Documents grouped by tag",
  });
  expect(within(grouped).getByRole("status").textContent).toBe("2 Documents");
  expect(
    within(grouped).getAllByRole("button", { name: "Attachment spec" }),
  ).toHaveLength(2);
  expect(within(grouped).getByText(/body match\./)).toBeTruthy();
  expect(
    grouped.querySelectorAll("[data-grouped-list-item][tabindex='0']"),
  ).toHaveLength(1);
  expect(documents.search).toHaveBeenLastCalledWith(
    "attachment",
    null,
    0,
    false,
    {
      tag_groups: [
        { group_id: "kind", tag_ids: ["spec"], include_empty: true },
      ],
    },
  );
});
