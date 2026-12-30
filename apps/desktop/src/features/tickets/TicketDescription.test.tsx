// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { join } from "node:path";
import {
  cleanup,
  fireEvent,
  isInaccessible,
  render,
  screen,
} from "@testing-library/react";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { preloadAllLazyViews } from "@/app/lazy-view";
import { TicketDescription } from "./TicketDescription";
import { TicketDetails } from "./TicketDetails";
import type { Ticket } from "@/lib/api/client";
import { TestReads } from "@/lib/workspace-reads/testing";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => []) }));

beforeAll(async () => {
  await preloadAllLazyViews();
});

afterEach(() => {
  cleanup();
  localStorage.clear();
});

function detail(
  body: string,
  id = "description",
  status: Ticket["status"] = "Todo",
  peek = false,
) {
  const ticket: Ticket = {
    id,
    reference: "T-FOLD1",
    title: "Description example",
    status,
    trashed: false,
    body,
    project_id: null,
    plan_id: null,
    availability: null,
    tags: [],
    parent: null,
    children: [],
    prerequisites: [],
  };
  return render(
    <TestReads primed={{ ticket }}>
      <TicketDetails
        selected={ticket.reference}
        opened={[ticket.reference]}
        mention={null}
        expanded={false}
        onExpand={vi.fn()}
        onReturn={vi.fn()}
        setSelected={vi.fn()}
        projects={[]}
        plans={[]}
        onMentionReady={vi.fn()}
        onClearMention={vi.fn()}
        peek={peek}
      />
    </TestReads>,
  );
}

test("the description folds strictly above 2,600 text characters and keeps a heading with its content", () => {
  const threshold = [
    "a".repeat(1090),
    "## Goal",
    "b".repeat(800),
    "c".repeat(706),
  ].join("\n\n");
  const short = detail(threshold);
  expect(screen.getByRole("heading", { name: "Goal" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: /more section/ })).toBeNull();
  short.unmount();

  detail(`${threshold}c`);
  expect(isInaccessible(screen.getByText("a".repeat(1090)))).toBe(false);
  expect(screen.queryByRole("heading", { name: "Goal" })).toBeNull();
  const fold = screen.getByRole("button", { name: "1 more section: Goal" });
  expect(fold.getAttribute("aria-expanded")).toBe("false");
  fireEvent.click(fold);
  expect(fold.getAttribute("aria-expanded")).toBe("true");
  expect(screen.getByRole("heading", { name: "Goal" })).toBeTruthy();
  expect(isInaccessible(screen.getByText("b".repeat(800)))).toBe(false);
});

const longSpec = [
  "Introduction. ".repeat(72),
  "## Solution",
  "Hidden design. ".repeat(115),
  "## User Stories",
  "Before acceptance contains the search phrase.",
  "## Testing Decisions",
  "The tests refer to [the project](https://example.com/project).",
  "## Migration",
  "Move the data.",
  "## Risks",
  "Keep a copy.",
  "## Acceptance criteria",
  "- [ ] Ready for review",
  "## More information",
  "After acceptance also contains the search phrase.",
].join("\n\n");

test("a long description names the hidden sections, keeps acceptance visible and remembers folds per ticket", () => {
  const referencedSpec =
    longSpec.replace(
      "[the project](https://example.com/project)",
      "[the project][project]",
    ) + "\n\n[project]: https://example.com/project";
  const original = detail(referencedSpec);
  const before =
    "5 more sections: Solution, User Stories, Testing Decisions, +2";
  const after = "1 more section: More information";
  expect(
    screen.getByRole("heading", { name: "Acceptance criteria" }),
  ).toBeTruthy();
  expect(isInaccessible(screen.getByText("Ready for review"))).toBe(false);
  expect(
    screen.getByRole("button", { name: before }).getAttribute("aria-expanded"),
  ).toBe("false");
  expect(
    screen.getByRole("button", { name: after }).getAttribute("aria-expanded"),
  ).toBe("false");

  fireEvent.click(screen.getByRole("button", { name: before }));
  expect(
    screen.getByRole("link", { name: "the project" }).getAttribute("href"),
  ).toBe("https://example.com/project");
  original.unmount();

  const another = detail(longSpec, "another-ticket");
  expect(
    screen.getByRole("button", { name: before }).getAttribute("aria-expanded"),
  ).toBe("false");
  another.unmount();

  detail(longSpec);
  expect(
    screen.getByRole("button", { name: before }).getAttribute("aria-expanded"),
  ).toBe("true");
  expect(
    screen.getByRole("button", { name: after }).getAttribute("aria-expanded"),
  ).toBe("false");
  expect(screen.getByRole("heading", { name: "User Stories" })).toBeTruthy();
});

test("a headingless description counts its hidden paragraphs", () => {
  detail(
    ["opening ".repeat(110), ...Array(4).fill("paragraph ".repeat(45))].join(
      "\n\n",
    ),
  );
  expect(
    screen.getByRole("button", { name: "4 more paragraphs" }),
  ).toBeTruthy();
});

test("Peek keeps a repeated heading and its fenced example together in the collapsed remainder", () => {
  const body = [
    "\uFEFF## Overview",
    "Opening 😀",
    "## Overview",
    "```md\r\n## Acceptance example\r\n- [x] Sample\r\n```",
  ].join("\r\n\r\n");
  detail(body, "peek-description", "Todo", true);

  expect(screen.getAllByRole("heading", { name: "Overview" })).toHaveLength(1);
  const fold = screen.getByRole("button", { name: "1 more section: Overview" });
  expect(fold.getAttribute("aria-expanded")).toBe("false");

  fireEvent.click(fold);
  expect(screen.getAllByRole("heading", { name: "Overview" })).toHaveLength(2);
  expect(isInaccessible(screen.getByText(/Acceptance example/))).toBe(false);
  expect(
    screen.queryByRole("heading", { name: "Acceptance example" }),
  ).toBeNull();
});

test("find opens every matching fold and editing shows the full description", async () => {
  const platform = vi
    .spyOn(window.navigator, "platform", "get")
    .mockReturnValue("MacIntel");
  try {
    detail(longSpec);
    fireEvent.keyDown(window, { key: "f", metaKey: true });
    const search = screen.getByRole("searchbox", {
      name: "Find in description",
    });
    fireEvent.change(search, { target: { value: "search phrase" } });
    expect(screen.getByRole("heading", { name: "User Stories" })).toBeTruthy();
    expect(
      screen.getByRole("heading", { name: "More information" }),
    ).toBeTruthy();
    fireEvent.keyDown(search, { key: "Escape" });
    expect(screen.queryByRole("searchbox")).toBeNull();

    fireEvent.keyDown(window, { key: "e" });
    const editor = await screen.findByRole("textbox", {
      name: "Description rich text",
    });
    expect(editor.textContent).toContain(
      "Before acceptance contains the search phrase.",
    );
    expect(screen.queryByRole("button", { name: /more section/ })).toBeNull();
  } finally {
    platform.mockRestore();
  }
});

test("find keeps the query and updates its count and folds when the description changes", () => {
  const platform = vi
    .spyOn(window.navigator, "platform", "get")
    .mockReturnValue("MacIntel");
  try {
    const { rerender } = render(
      <TicketDescription ticketId="refresh" source={longSpec} />,
    );
    fireEvent.keyDown(window, { key: "f", metaKey: true });
    const search = screen.getByRole<HTMLInputElement>("searchbox", {
      name: "Find in description",
    });
    fireEvent.change(search, { target: { value: "search phrase" } });
    expect(screen.getByRole("status").textContent).toBe("1 of 2");

    rerender(
      <TicketDescription
        ticketId="refresh"
        source={longSpec.replaceAll("search phrase", "updated text")}
      />,
    );
    expect(search.value).toBe("search phrase");
    expect(screen.getByRole("status").textContent).toBe("No matches");
    expect(screen.queryByRole("heading", { name: "User Stories" })).toBeNull();
  } finally {
    platform.mockRestore();
  }
});

test("find highlights stay with each cached ticket and closing one preserves the other", () => {
  class TestHighlight extends Set<Range> {
    constructor(...ranges: Range[]) {
      super(ranges);
    }
  }
  const highlights = new Map<string, TestHighlight>();
  vi.stubGlobal("CSS", { ...globalThis.CSS, highlights });
  vi.stubGlobal("Highlight", TestHighlight);
  const platform = vi
    .spyOn(window.navigator, "platform", "get")
    .mockReturnValue("MacIntel");
  const pages = (selected: string) => (
    <>
      <section hidden={selected !== "first"}>
        <TicketDescription ticketId="first" source="Find the first phrase." />
      </section>
      <section hidden={selected !== "second"}>
        <TicketDescription ticketId="second" source="Find the other phrase." />
      </section>
    </>
  );
  const highlighted = () =>
    Array.from(highlights.get("ticket-description-find") ?? [], (range) =>
      range.toString(),
    );
  const query = (value: string) => {
    fireEvent.keyDown(window, { key: "f", metaKey: true });
    fireEvent.change(screen.getByRole("searchbox"), { target: { value } });
  };
  try {
    const view = render(pages("first"));
    query("first phrase");
    expect(highlighted()).toEqual(["first phrase"]);

    view.rerender(pages("second"));
    query("other phrase");
    view.rerender(pages("first"));
    expect(screen.getByRole("status").textContent).toBe("1 of 1");
    expect(highlighted()).toEqual(["first phrase", "other phrase"]);

    fireEvent.keyDown(screen.getByRole("searchbox"), { key: "Escape" });
    expect(highlighted()).toEqual(["other phrase"]);
    view.rerender(pages("second"));
    expect(screen.getByRole("status").textContent).toBe("1 of 1");
    view.unmount();
    expect(highlights.size).toBe(0);
  } finally {
    platform.mockRestore();
    vi.unstubAllGlobals();
  }
});

test("refreshing a hidden description's find match leaves the shared scroll position alone", () => {
  const platform = vi
    .spyOn(window.navigator, "platform", "get")
    .mockReturnValue("MacIntel");
  const page = (hidden: boolean, source: string) => (
    <div className="detail-scroll">
      <section hidden={hidden}>
        <TicketDescription ticketId="cached" source={source} />
      </section>
    </div>
  );
  try {
    const view = render(page(false, "Find this phrase."));
    const scroller =
      view.container.querySelector<HTMLElement>(".detail-scroll")!;
    Object.defineProperty(scroller, "clientHeight", { value: 100 });
    scroller.scrollTop = 250;
    fireEvent.keyDown(window, { key: "f", metaKey: true });
    fireEvent.change(screen.getByRole("searchbox"), {
      target: { value: "this phrase" },
    });
    expect(scroller.scrollTop).toBeLessThan(250);

    scroller.scrollTop = 250;
    view.rerender(page(true, "A refresh repeats this phrase and this phrase."));
    expect(scroller.scrollTop).toBe(250);
    view.rerender(
      page(false, "A refresh repeats this phrase and this phrase."),
    );
    expect(screen.getByRole("status").textContent).toBe("1 of 2");
    expect(scroller.scrollTop).toBe(250);
  } finally {
    platform.mockRestore();
  }
});

test("the review card's acceptance count returns from Edit to the visible checklist", async () => {
  detail(longSpec, "in-review", "In review");
  const acceptance = screen.getByRole("button", { name: "Acceptance 0 of 1" });
  fireEvent.keyDown(window, { key: "e" });
  const editor = await screen.findByRole("textbox", {
    name: "Description rich text",
  });
  expect(editor.textContent).toContain(
    "Before acceptance contains the search phrase.",
  );
  fireEvent.click(acceptance);
  const checklist = screen.getByRole("heading", {
    name: "Acceptance criteria",
  });
  expect(document.activeElement).toBe(checklist);
  expect(screen.queryByRole("heading", { name: "User Stories" })).toBeNull();
});

test("wraps GFM tables and code blocks in horizontal-only doc-table-wrap and doc-code-pre with token scroll shadows", () => {
  const source = [
    "## Schema",
    "",
    "| Trigger | Region | State | Action | Outcome |",
    "| --- | --- | --- | --- | --- |",
    "| Timeout | us-east-1 | Active | Join | 200 OK |",
    "",
    "```sql",
    "CREATE UNIQUE INDEX CONCURRENTLY idx_capture_lease_token ON payment_captures (checkout_token, region);",
    "```",
  ].join("\n");

  const { container } = render(
    <TicketDescription ticketId="tables" source={source} />,
  );

  const tableWrap = container.querySelector(".doc-table-wrap");
  expect(tableWrap).not.toBeNull();
  expect(tableWrap?.classList.contains("markdown-table-scroll")).toBe(true);
  expect(tableWrap?.classList.contains("q-scroll")).toBe(true);

  const codePre = container.querySelector(".doc-code-pre");
  expect(codePre).not.toBeNull();
  expect(codePre?.tagName).toBe("PRE");
  expect(codePre?.classList.contains("q-scroll")).toBe(true);

  const css = readFileSync(
    join(__dirname, "ticket-description.css"),
    "utf8",
  ).replace(/\/\*[\s\S]*?\*\//g, "");
  expect(css).toContain(".doc-table-wrap");
  expect(css).toContain(".doc-code-pre");
  expect(css).toContain("overflow-x: auto");
  expect(css).toContain("overflow-y: hidden");
  expect(css).toContain("background-attachment: local, local, scroll, scroll");
  expect(css).toContain("data-theme");
});

test("folds completed acceptance criteria when more than 6 criteria exist and keeps <= 6 criteria expanded", () => {
  const sevenCriteria = [
    "## Acceptance criteria",
    "- [x] First completed criterion",
    "- [x] Second completed criterion",
    "- [x] Third completed criterion",
    "- [x] Fourth completed criterion",
    "- [ ] Fifth pending criterion",
    "- [ ] Sixth pending criterion",
    "- [ ] Seventh pending criterion",
  ].join("\n");

  const view = render(
    <TicketDescription ticketId="criteria-7" source={sevenCriteria} />,
  );

  // Completed items are folded initially; pending items remain visible.
  expect(isInaccessible(screen.getByText("First completed criterion"))).toBe(
    true,
  );
  expect(isInaccessible(screen.getByText("Fourth completed criterion"))).toBe(
    true,
  );
  expect(isInaccessible(screen.getByText("Fifth pending criterion"))).toBe(
    false,
  );
  expect(isInaccessible(screen.getByText("Seventh pending criterion"))).toBe(
    false,
  );

  const toggle = screen.getByRole("button", {
    name: "Show 4 completed criteria",
  });
  expect(toggle.getAttribute("aria-expanded")).toBe("false");

  fireEvent.click(toggle);
  expect(
    screen
      .getByRole("button", { name: "Hide 4 completed criteria" })
      .getAttribute("aria-expanded"),
  ).toBe("true");
  expect(isInaccessible(screen.getByText("First completed criterion"))).toBe(
    false,
  );
  expect(isInaccessible(screen.getByText("Fourth completed criterion"))).toBe(
    false,
  );

  // Exactly 6 criteria does not fold completed items.
  const sixCriteria = [
    "## Acceptance criteria",
    "- [x] Done one",
    "- [x] Done two",
    "- [ ] Open three",
    "- [ ] Open four",
    "- [ ] Open five",
    "- [ ] Open six",
  ].join("\n");
  view.rerender(
    <TicketDescription ticketId="criteria-6" source={sixCriteria} />,
  );
  expect(isInaccessible(screen.getByText("Done one"))).toBe(false);
  expect(
    screen.queryByRole("button", { name: /completed criteria/i }),
  ).toBeNull();
});

test("folded acceptance criteria keep unfinished descendants and their parents visible", () => {
  const source = [
    "## Acceptance criteria",
    "- [ ] Pending parent",
    "  - [x] Completed child",
    "  - [ ] Pending sibling",
    "- [x] Completed parent",
    "  - [x] Second completed child",
    "  - [ ] Pending descendant",
    "- [x] Completed leaf",
  ].join("\n");
  render(<TicketDescription ticketId="nested-criteria" source={source} />);

  for (const title of [
    "Pending parent",
    "Pending sibling",
    "Completed parent",
    "Pending descendant",
  ]) {
    expect(isInaccessible(screen.getByText(title)), title).toBe(false);
  }
  for (const title of [
    "Completed child",
    "Second completed child",
    "Completed leaf",
  ]) {
    expect(isInaccessible(screen.getByText(title)), title).toBe(true);
  }

  fireEvent.click(
    screen.getByRole("button", { name: "Show 3 completed criteria" }),
  );
  expect(isInaccessible(screen.getByText("Completed child"))).toBe(false);
  expect(isInaccessible(screen.getByText("Second completed child"))).toBe(
    false,
  );
});

test("leaves Find to a Tabs panel beside the ticket", () => {
  detail("Some text");
  const panel = document.createElement("div");
  panel.setAttribute("data-tabs-panel", "");
  document.body.append(panel);
  expect(fireEvent.keyDown(panel, { key: "f", metaKey: true })).toBe(true);
  panel.remove();
});
