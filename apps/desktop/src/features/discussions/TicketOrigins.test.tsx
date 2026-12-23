// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  renderHook,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  DocumentNavigation,
  PlanNavigation,
} from "@/features/documents/navigation";
import {
  discussions,
  type TicketDiscussionOrigin,
} from "@/lib/api/discussions";
import { returned, useReturnedDiscussion } from "./return-to";
import { TicketOrigins } from "./TicketOrigins";

vi.mock("@/lib/api/discussions", () => ({
  discussions: { ticketOrigins: vi.fn() },
}));

vi.mock("@/features/attachments/AttachmentPreview", () => ({
  AttachmentPreview: ({ target }: { target: { id: string } }) => (
    <div role="dialog" aria-label={`File ${target.id}`} />
  ),
}));

const origin: TicketDiscussionOrigin = {
  source_title: "Payments",
  source_ticket_reference: null,
  outcome: {
    id: "a1",
    discussion_id: "d1",
    kind: "ticket",
    revision: null,
    partial: false,
    target_id: "t1",
    quote: "retry automatically",
    editing_agent: null,
    created_at: "2026-01-02T00:00:00.000Z",
    target: { reference: "T-1", title: "Guard retries", trashed: false },
  },
  discussion: {
    id: "d1",
    source: { kind: "document", id: "doc" },
    anchor: null,
    file: null,
    anchor_state: { state: "missing" },
    resolved_at: null,
    created_at: "2026-01-01T00:00:00.000Z",
    updated_at: "2026-01-01T00:00:00.000Z",
    entry_count: 1,
    first_entry: {
      id: "e1",
      discussion_id: "d1",
      parent_id: null,
      body: "What if the payment succeeded?",
      editing_agent: null,
      created_at: "2026-01-01T00:00:00.000Z",
      updated_at: "2026-01-01T00:00:00.000Z",
    },
    outcomes: [],
  },
};

const openDocument = vi.fn();
const show = () =>
  render(
    <DocumentNavigation.Provider value={openDocument}>
      <TicketOrigins reference="T-1" revision="1" />
    </DocumentNavigation.Provider>,
  );

afterEach(() => {
  cleanup();
  returned();
  vi.clearAllMocks();
});

describe("A ticket's originating discussion", () => {
  it("shows the quote and comment and opens the discussion on its Document", async () => {
    vi.mocked(discussions.ticketOrigins).mockResolvedValue([origin]);
    show();
    expect(
      await screen.findByText("retry automatically", {
        selector: "blockquote",
      }),
    ).toBeTruthy();
    expect(screen.getByText("What if the payment succeeded?")).toBeTruthy();
    expect(screen.getByText("Source changed")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /Payments/ }));
    expect(openDocument).toHaveBeenCalledWith("doc");
    const asked = renderHook(() => useReturnedDiscussion("doc"));
    expect(asked.result.current).toBe("d1");
  });

  it("opens the File a discussion is on", async () => {
    vi.mocked(discussions.ticketOrigins).mockResolvedValue([
      {
        ...origin,
        source_title: "screen.png",
        discussion: {
          ...origin.discussion,
          source: { kind: "attachment", id: "f1" },
          anchor_state: { state: "changed" },
        },
      },
    ]);
    show();
    fireEvent.click(await screen.findByRole("button", { name: /screen.png/ }));
    expect(screen.getByText("Source changed")).toBeTruthy();
    expect(screen.getByRole("dialog", { name: "File f1" })).toBeTruthy();
    expect(openDocument).not.toHaveBeenCalled();
    const asked = renderHook(() => useReturnedDiscussion("f1"));
    expect(asked.result.current).toBe("d1");
  });

  it("opens the Ticket a discussion is on", async () => {
    vi.mocked(discussions.ticketOrigins).mockResolvedValue([
      {
        ...origin,
        source_title: "T-9 Checkout",
        source_ticket_reference: "T-9",
        discussion: {
          ...origin.discussion,
          source: { kind: "ticket_update", id: "t9/a1" },
        },
      },
    ]);
    const openTicket = vi.fn();
    render(
      <TicketOrigins reference="T-1" revision="1" onOpenTicket={openTicket} />,
    );
    fireEvent.click(await screen.findByRole("button", { name: /Checkout/ }));
    expect(openTicket).toHaveBeenCalledWith("T-9");
    const asked = renderHook(() => useReturnedDiscussion("t9"));
    expect(asked.result.current).toBe("d1");
  });

  it("takes no room on a ticket made some other way", async () => {
    vi.mocked(discussions.ticketOrigins).mockResolvedValue([]);
    const { container } = show();
    await waitFor(() => expect(discussions.ticketOrigins).toHaveBeenCalled());
    expect(container.textContent).toBe("");
  });

  it("says when the discussion could not be read", async () => {
    vi.mocked(discussions.ticketOrigins).mockRejectedValue(new Error("locked"));
    show();
    expect(await screen.findByRole("alert")).toBeTruthy();
  });

  it("opens a Plan's discussion on the Plan", async () => {
    vi.mocked(discussions.ticketOrigins).mockResolvedValue([
      {
        ...origin,
        discussion: {
          ...origin.discussion,
          source: { kind: "plan", id: "plan-1" },
          anchor_state: { state: "whole" },
        },
      },
    ]);
    const openPlan = vi.fn();
    render(
      <PlanNavigation.Provider value={openPlan}>
        <TicketOrigins reference="T-1" revision="1" />
      </PlanNavigation.Provider>,
    );

    fireEvent.click(await screen.findByRole("button", { name: /Payments/ }));

    expect(openPlan).toHaveBeenCalledWith("plan-1");
  });
});
