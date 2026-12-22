import { withTicketRowFixtures } from "@/test/ticket-row-fixtures";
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
import { releaseGuide } from "./release-guide";

function installTicketFixture(longDescription: boolean) {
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

  if (longDescription)
    tickets.unshift(
      ticketFor("T-DS42", {
        title: "Prepare the release handoff",
        availability: "Ready",
        body:
          releaseGuide +
          "\n\n## Acceptance criteria\n\n- [ ] Review both pane widths\n- [ ] Verify keyboard focus after returning",
      }),
    );
  mockWindows("main");
  mockIPC(
    withTicketRowFixtures((command, payload) => {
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
            (!filter.availability ||
              ticket.availability === filter.availability) &&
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
          : matches
              .slice(filter.offset, filter.offset + filter.limit)
              .map((ticket) => ({ ticket, latest_update: null }));
      }
      return bridgeDefault(command, reference ? { reference } : {});
    }),
  );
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
  const bulk = useBulkEdit(() => workspace.refresh());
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

function FilteredTickets({ longDescription }: { longDescription: boolean }) {
  useLayoutEffect(
    () => installTicketFixture(longDescription),
    [longDescription],
  );
  return (
    <TestReads key={String(longDescription)}>
      <Tickets />
    </TestReads>
  );
}

const meta = {
  title: "Product Examples/Tickets",
  component: FilteredTickets,
  tags: ["autodocs"],
  args: { longDescription: false },
  parameters: {
    layout: "fullscreen",
    docs: {
      story: { inline: false, height: "560px" },
      description: {
        component: [
          "Open a ticket in the Todo list. Switch between split and narrow views and use Back or Escape. Return focus to the opening row, or to the list heading if the filter removed it.",
          "Use Release Checklist to inspect a long description. Expand the folded sections above Acceptance criteria, then close the detail. The checklist stays visible while the extra context is folded.",
          "[Ticket workspace source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/tickets/TicketWorkspaceView.tsx) · [Read the guide in Documents](./?path=/story/product-examples-documents--release-guide)",
        ].join("\n\n"),
      },
    },
  },
} satisfies Meta<typeof FilteredTickets>;
export default meta;

export const FilteredList: StoryObj<typeof meta> = {
  tags: [
    "canonical",
    "manifest",
    "intent-tickets",
    "intent-filtered-list",
    "intent-return-to-ticket",
  ],
};
export const ReleaseChecklist: StoryObj<typeof meta> = {
  args: { longDescription: true },
  tags: [
    "canonical",
    "manifest",
    "intent-long-ticket",
    "intent-acceptance-criteria",
  ],
};
