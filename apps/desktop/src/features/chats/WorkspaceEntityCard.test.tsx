// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { TicketNavigation } from "@/features/tickets/navigation";
import { SentLinksContext } from "@/features/chats/files";
import { TestReads } from "@/lib/workspace-reads/testing";
import { ticketFor } from "@/features/tickets/open-ticket/parts/ticket-fixture";
import { WorkspaceEntityCard } from "./WorkspaceEntityCard";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

test("renders StatusIcon, mono reference, metadata, title, and Open button calling TicketNavigation", () => {
  const openTicket = vi.fn();
  const { container } = render(
    <TicketNavigation.Provider value={openTicket}>
      <WorkspaceEntityCard
        reference="T-UB692"
        title="Stop dev build from wiping live DB"
        status="In review"
        project="ticketd"
        summary="Added dev workspace guard in storage.rs"
      />
    </TicketNavigation.Provider>,
  );

  const card = container.querySelector(".rich-entity-card");
  expect(card).not.toBeNull();
  expect(screen.getByText("T-UB692").className).toContain("ui-reference");
  expect(screen.getByText("In review")).toBeTruthy();
  expect(screen.getByText("ticketd")).toBeTruthy();
  expect(screen.getByText("Stop dev build from wiping live DB")).toBeTruthy();
  expect(
    screen.getByText("Added dev workspace guard in storage.rs"),
  ).toBeTruthy();

  const openBtn = screen.getByRole("button", { name: "Open T-UB692" });
  expect(openBtn.getAttribute("type")).toBe("button");
  expect(openBtn.textContent).toContain("Open");
  fireEvent.click(openBtn);
  expect(openTicket).toHaveBeenCalledExactlyOnceWith("T-UB692");
});

test("enriches ticket title, status, and trashed state from SentLinksContext when not explicitly passed", () => {
  const openTicket = vi.fn();
  render(
    <TicketNavigation.Provider value={openTicket}>
      <SentLinksContext.Provider
        value={{
          links: [
            {
              kind: "ticket",
              id: "t-692",
              reference: "T-UB692",
              title: "Linked guard task",
              status: "In progress",
            },
            {
              kind: "ticket",
              id: "t-700",
              reference: "T-UB700",
              title: "Old task",
              status: "Canceled",
            },
          ],
          trashed: ["t-700"],
        }}
      >
        <WorkspaceEntityCard reference="T-UB692" />
        <WorkspaceEntityCard reference="T-UB700" />
      </SentLinksContext.Provider>
    </TicketNavigation.Provider>,
  );

  expect(screen.getByText("Linked guard task")).toBeTruthy();
  expect(screen.getByText("In progress")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Open T-UB692" }));
  expect(openTicket).toHaveBeenCalledWith("T-UB692");

  expect(screen.getByText(/\(in Trash\)/)).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Open T-UB700" })).toBeNull();
});

test("enriches from live WorkspaceReads when mounted inside TestReads without throwing outside", () => {
  const primedTicket = ticketFor("T-UB717", {
    title: "Calm transcript stream",
    status: "Done",
    progress_summary: {
      activity_id: "act-1",
      brief: { text: "Shipped callouts and outline rail", truncated: false },
      reported_at: "2026-12-08T00:00:00Z",
      updated_at: "2026-12-08T00:00:00Z",
      editing_agent: "Claude",
      supporting_document_id: null,
    },
  });

  render(
    <TestReads primed={{ ticket: primedTicket }}>
      <TicketNavigation.Provider value={vi.fn()}>
        <WorkspaceEntityCard reference="T-UB717" />
      </TicketNavigation.Provider>
    </TestReads>,
  );

  expect(screen.getByText("Calm transcript stream")).toBeTruthy();
  expect(screen.getByText("Done")).toBeTruthy();
  expect(screen.getByText("Shipped callouts and outline rail")).toBeTruthy();
});

test("rich-blocks CSS keeps >= 12px text floor and <= 500 weight on entity card metadata", () => {
  const rolesCss = readFileSync(
    join(__dirname, "../../components/ui/surface-roles/chats-rich-blocks.css"),
    "utf8",
  );
  expect(rolesCss).toContain("background: var(--surface)");
  expect(rolesCss).not.toMatch(/font-weight:\s*(600|700)/);
  expect(rolesCss).not.toMatch(/font-size:\s*(?:[0-9]|10|11)px/);
});
