// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { join } from "node:path";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { computeSmartStickyTop } from "./detail-scroll";
import { TicketDetails } from "./TicketDetails";
import type { Ticket } from "@/lib/api/client";
import { TestReads } from "@/lib/workspace-reads/testing";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => []) }));
afterEach(() => {
  vi.useRealTimers();
  cleanup();
});

test("relationship navigation replaces the reference and focuses it outside the scrolling document", () => {
  const props = {
    mention: null,
    expanded: false,
    onExpand: vi.fn(),
    onReturn: vi.fn(),
    setSelected: vi.fn(),
    projects: [],
    plans: [],
    onMentionReady: vi.fn(),
    onClearMention: vi.fn(),
  };
  const view = (selected: string) => (
    <TestReads>
      <TicketDetails {...props} selected={selected} />
    </TestReads>
  );
  const { rerender } = render(view("T-KQ39"));
  const previous = screen.getByRole("heading", { name: "T-KQ39" });
  previous.focus();
  rerender(view("T-KQ21"));
  const heading = screen.getByRole("heading", { name: "T-KQ21" });
  expect(document.activeElement).toBe(heading);
  expect(heading.closest(".detail-scroll")).toBeNull();
  expect(document.querySelector(".detail-scroll")).toBeTruthy();
});

test("trashed ticket descriptions remain readable without editing controls", () => {
  const ticket: Ticket = {
    id: "trash",
    reference: "T-KQ2",
    title: "Trashed",
    status: "Todo",
    trashed: true,
    body: "# Archived context\n\n[Reference](https://example.com)\n\n- [ ] Preserved",
    project_id: null,
    plan_id: null,
    availability: null,
    tags: [],
    parent: null,
    children: [],
    prerequisites: [],
  };
  render(
    <TestReads primed={{ ticket }}>
      <TicketDetails
        selected="T-KQ2"
        mention={null}
        expanded={false}
        onExpand={vi.fn()}
        onReturn={vi.fn()}
        setSelected={vi.fn()}
        opened={["T-KQ2"]}
        onMentionReady={vi.fn()}
        onClearMention={vi.fn()}
        projects={[]}
        plans={[]}
      />
    </TestReads>,
  );
  expect(
    screen.getByRole("heading", { name: "Archived context" }),
  ).toBeTruthy();
  expect(screen.getByRole("link", { name: "Reference" })).toBeTruthy();
  // A read-only checklist box is a drawn glyph, not a disabled control.
  expect(screen.getByRole("img", { name: "Not done" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Edit description" })).toBeNull();
  expect(
    screen.queryByRole("textbox", { name: "Description rich text" }),
  ).toBeNull();
  // One notice holds the state and the way back; the header has no Restore.
  const notice = screen.getByText("In Trash. Relationships are kept.");
  expect(
    notice.closest('[data-slot="alert"]')?.querySelector("button")?.textContent,
  ).toBe("Restore");
  const header = document.querySelector(".detail-header") as HTMLElement;
  expect(header.querySelector("button")?.textContent).not.toBe("Restore");
});

test("the full-width view marks the reading column and drops the repeated heading", () => {
  const ticket: Ticket = {
    id: "wide",
    reference: "T-KQ3",
    title: "Wide",
    status: "Todo",
    trashed: false,
    body: "Readable",
    project_id: null,
    plan_id: null,
    availability: null,
    tags: [],
    parent: null,
    children: [],
    prerequisites: [],
  };
  const { container } = render(
    <TestReads primed={{ ticket }}>
      <TicketDetails
        selected="T-KQ3"
        mention={null}
        expanded
        onExpand={vi.fn()}
        onReturn={vi.fn()}
        setSelected={vi.fn()}
        opened={["T-KQ3"]}
        onMentionReady={vi.fn()}
        onClearMention={vi.fn()}
        projects={[]}
        plans={[]}
      />
    </TestReads>,
  );
  expect(
    container.querySelector(".ticket-detail")?.getAttribute("data-expanded"),
  ).toBe("true");
  expect(screen.queryByText("Ticket details")).toBeNull();
  fireEvent.keyDown(screen.getByRole("button", { name: "Ticket actions" }), {
    key: "Enter",
  });
  expect(
    screen.getByRole("menuitem", { name: "Show beside the list" }),
  ).toBeTruthy();
});

test("the detail pane has a single vertical scroller with quiet auto-fade scrollbar and no nested rail overflow", () => {
  vi.useFakeTimers();
  const ticket: Ticket = {
    id: "scroll-1",
    reference: "T-KQ4",
    title: "Quiet scroll",
    status: "Todo",
    trashed: false,
    body: "Body copy",
    project_id: null,
    plan_id: null,
    availability: null,
    tags: [],
    parent: null,
    children: [],
    prerequisites: [],
  };
  render(
    <TestReads primed={{ ticket }}>
      <TicketDetails
        selected="T-KQ4"
        mention={null}
        expanded
        onExpand={vi.fn()}
        onReturn={vi.fn()}
        setSelected={vi.fn()}
        opened={["T-KQ4"]}
        onMentionReady={vi.fn()}
        onClearMention={vi.fn()}
        projects={[]}
        plans={[]}
      />
    </TestReads>,
  );
  const scroller = document.querySelector<HTMLElement>(".detail-scroll")!;
  expect(scroller.classList.contains("q-scroll")).toBe(true);
  expect(scroller.classList.contains("is-scrolling")).toBe(false);
  fireEvent.scroll(scroller);
  expect(scroller.classList.contains("is-scrolling")).toBe(true);
  act(() => {
    vi.advanceTimersByTime(750);
  });
  expect(scroller.classList.contains("is-scrolling")).toBe(false);

  const railCss = readFileSync(
    join(__dirname, "ticket-detail.css"),
    "utf8",
  ).replace(/\/\*[\s\S]*?\*\//g, "");
  const railRule = railCss.match(/\.ticket-detail-rail\s*\{[^}]*\}/)?.[0] ?? "";
  expect(railRule).toContain("overflow: visible");
  expect(railRule).not.toMatch(/overflow:\s*(auto|scroll)/);
  expect(railRule).not.toMatch(/max-height:/);
  expect(railRule).not.toMatch(/scrollbar-width:/);
});

test("computeSmartStickyTop tracks scroll delta bi-directionally and clamps within rail bounds", () => {
  // Short rail stays pinned at top = 20px
  expect(
    computeSmartStickyTop({
      currentTop: 20,
      deltaY: 200,
      scrollerHeight: 700,
      railHeight: 400,
    }),
  ).toBe(20);

  // Tall rail (900px) in 500px viewport: minTop = 500 - 900 - 20 = -420
  let top = computeSmartStickyTop({
    currentTop: 20,
    deltaY: 0,
    scrollerHeight: 500,
    railHeight: 900,
  });
  expect(top).toBe(20);

  // Scroll down 200px -> top moves to -180
  top = computeSmartStickyTop({
    currentTop: top,
    deltaY: 200,
    scrollerHeight: 500,
    railHeight: 900,
  });
  expect(top).toBe(-180);

  // Scroll down another 400px -> clamps at bottom edge (-420)
  top = computeSmartStickyTop({
    currentTop: top,
    deltaY: 400,
    scrollerHeight: 500,
    railHeight: 900,
  });
  expect(top).toBe(-420);

  // Reverse scroll up 100px -> immediately reveals top without needing scrollTop = 0
  top = computeSmartStickyTop({
    currentTop: top,
    deltaY: -100,
    scrollerHeight: 500,
    railHeight: 900,
  });
  expect(top).toBe(-320);

  // Scroll up past top edge -> clamps cleanly back to 20px
  top = computeSmartStickyTop({
    currentTop: top,
    deltaY: -500,
    scrollerHeight: 500,
    railHeight: 900,
  });
  expect(top).toBe(20);
});

test("docked TicketDetails beside Chat keeps quiet scroll and omits the redundant return breadcrumb", () => {
  const ticket: Ticket = {
    id: "docked-1",
    reference: "T-KQ5",
    title: "Docked beside chat",
    status: "In progress",
    trashed: false,
    body: "Body copy",
    project_id: null,
    plan_id: null,
    availability: null,
    tags: [],
    parent: null,
    children: [],
    prerequisites: [],
  };
  render(
    <TestReads primed={{ ticket }}>
      <TicketDetails
        selected="T-KQ5"
        mention={null}
        expanded={false}
        docked
        onExpand={vi.fn()}
        onReturn={vi.fn()}
        setSelected={vi.fn()}
        opened={["T-KQ5"]}
        onMentionReady={vi.fn()}
        onClearMention={vi.fn()}
        projects={[]}
        plans={[]}
        returnLabel="Chats"
        backTo="Discuss"
      />
    </TestReads>,
  );
  expect(
    document.querySelector(".detail-scroll")?.classList.contains("q-scroll"),
  ).toBe(true);
  expect(document.querySelector(".return-to-list")).toBeNull();
  fireEvent.keyDown(screen.getByRole("button", { name: "Ticket actions" }), {
    key: "Enter",
  });
  expect(screen.getByRole("menuitem", { name: "Expand ticket" })).toBeTruthy();
  expect(
    screen.getByRole("menuitem", { name: "Close ticket details" }),
  ).toBeTruthy();
});
