import type { Meta, StoryObj } from "@storybook/react-vite";
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { useEffect, useLayoutEffect, useState } from "react";
import { TicketWorkspaceView } from "@/features/tickets/TicketWorkspaceView";
import { useBulkEdit } from "@/features/tickets/useBulkEdit";
import { useTicketWorkspace } from "@/features/tickets/useTicketWorkspace";
import { ticketFor } from "@/features/tickets/open-ticket/parts/ticket-fixture";
import { Button } from "@/components/ui/button";
import { installWidthQueries } from "@/lib/width-queries";
import { TestReads } from "@/lib/workspace-reads/testing";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { bridgeDefault } from "@/test/bridge-defaults";
import type { FindFilter } from "@/lib/api/client";

function fixture() {
  const signal = fakeChangeSignal();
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
    ticketFor("T-DS41", { title: "Update account settings", status: "Done" }),
  );
  function install() {
    mockWindows("main");
    mockIPC(
      (command, payload) => {
        const { filter, reference, projection } = (payload ?? {}) as {
          filter?: FindFilter;
          reference?: string;
          projection?: string;
        };
        if (command === "plugin:event|listen") throw new Error("No native event stream in the catalog");
        if (command === "show_ticket")
          return tickets.find((ticket) => ticket.reference === reference);
        if (
          filter &&
          (command === "find_tickets_with_updates" ||
            command === "count_tickets")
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
              done: matches.length - todo,
              in_progress: 0,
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
      },
    );
    const stop = installWidthQueries(document.body);
    return () => {
      stop();
      clearMocks();
    };
  }
  function complete(reference: string) {
    const index = tickets.findIndex((ticket) => ticket.reference === reference);
    tickets[index] = { ...tickets[index]!, status: "Done", availability: null };
    signal.change();
  }
  return { install, signal, complete };
}

function Tickets({ data }: { data: ReturnType<typeof fixture> }) {
  const workspace = useTicketWorkspace(
    () => {},
    () => {},
  );
  const bulk = useBulkEdit(workspace.refresh);
  const { setStatus, selected } = workspace;
  useEffect(() => setStatus("Todo"), [setStatus]);
  return (
    <div className="flex h-dvh flex-col bg-surface">
      <div className="flex items-center justify-between gap-2 p-2">
        <span>Open a Ticket, resize the pane, then return to the list.</span>
        <Button
          variant="outline"
          size="sm"
          disabled={!selected}
          onClick={() => selected && data.complete(selected)}
        >
          Simulate completion elsewhere
        </Button>
      </div>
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
  const [data] = useState(fixture);
  useLayoutEffect(data.install, [data]);
  return (
    <TestReads signal={data.signal}>
      <Tickets data={data} />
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
