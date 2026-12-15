import type { Meta, StoryObj } from "@storybook/react-vite";
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { useEffect, useLayoutEffect } from "react";
import { TicketWorkspaceView } from "@/features/tickets/TicketWorkspaceView";
import { useBulkEdit } from "@/features/tickets/useBulkEdit";
import { useTicketWorkspace } from "@/features/tickets/useTicketWorkspace";
import { ticketFor } from "@/features/tickets/open-ticket/parts/ticket-fixture";
import { installWidthQueries } from "@/lib/width-queries";
import { TestReads } from "@/lib/workspace-reads/testing";
import { bridgeDefault } from "@/test/bridge-defaults";
import type { FindFilter } from "@/lib/api/client";

function installTicketFixture() {
  const tickets = Array.from({ length: 40 }, (_, index) =>
    ticketFor(`T-DS${index + 1}`, {
      title:
        index === 23 ? "Review release notes" : `Review milestone ${index + 1}`,
      body:
        index === 23
          ? "Check the published release notes."
          : `Verify milestone ${index + 1} with the release team.`,
      availability: "Ready",
    }),
  );
  tickets.push(
    ticketFor("T-DS41", {
      title: "Update account settings",
      status: "In progress",
    }),
  );
  mockWindows("main");
  mockIPC((command, payload) => {
    const { filter, reference, projection } = (payload ?? {}) as {
      filter?: FindFilter;
      reference?: string;
      projection?: string;
    };
    if (command === "plugin:event|listen")
      throw new Error("No native event stream in the catalog");
    if (command === "show_ticket")
      return tickets.find((ticket) => ticket.reference === reference);
    if (
      filter &&
      (command === "find_tickets_with_updates" || command === "count_tickets")
    ) {
      const matches = tickets.filter(
        (ticket) =>
          (!filter.status || ticket.status === filter.status) &&
          ticket.title.toLowerCase().includes(filter.query.toLowerCase()),
      );
      if (command === "count_tickets") {
        const todo = matches.filter(
          (ticket) => ticket.status === "Todo",
        ).length;
        return {
          total: matches.length,
          todo,
          done: 0,
          in_progress: matches.length - todo,
          in_review: 0,
          canceled: 0,
          duplicate: 0,
        };
      }
      return projection
        ? { items: matches, omitted: false }
        : matches.map((ticket) => ({ ticket, latest_update: null }));
    }
    return bridgeDefault(command, reference ? { reference } : {});
  });
  const stop = installWidthQueries(document.body);
  return () => {
    stop();
    clearMocks();
  };
}

function Tickets() {
  const workspace = useTicketWorkspace(
    () => {},
    () => {},
  );
  const bulk = useBulkEdit(workspace.refresh);
  const { setStatus } = workspace;
  useEffect(() => setStatus("Todo"), [setStatus]);
  return (
    <div className="flex h-dvh flex-col bg-surface">
      <p className="p-2">
        Open a ticket and resize the pane. To try returning to a missing row,
        change Filters → Status to In progress in split view, then close the
        detail.
      </p>
      <TicketWorkspaceView
        workspace={workspace}
        bulk={bulk}
        hidden={false}
        inboxTarget={null}
        onCreate={() => {}}
      />
    </div>
  );
}

function FilteredTickets() {
  useLayoutEffect(installTicketFixture, []);
  return (
    <TestReads>
      <Tickets />
    </TestReads>
  );
}

const meta = {
  title: "Product Examples/Tickets",
  component: FilteredTickets,
  parameters: { layout: "fullscreen" },
} satisfies Meta<typeof FilteredTickets>;
export default meta;

export const FilteredList: StoryObj<typeof meta> = {};
