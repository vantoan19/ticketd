// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { preloadAllLazyViews } from "@/app/lazy-view";
import { TicketDetails } from "./TicketDetails";
import type { Ticket } from "@/lib/api/client";
import { TestReads } from "@/lib/workspace-reads/testing";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => []) }));
beforeAll(async () => {
  await preloadAllLazyViews();
});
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
  expect(
    screen.getByRole("button", { name: "Show beside the list" }),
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
  expect(screen.getByRole("button", { name: "Expand ticket" })).toBeTruthy();
  expect(
    screen.getByRole("button", { name: "Close ticket details" }),
  ).toBeTruthy();
});
