import type { Meta, StoryObj } from "@storybook/react-vite";
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { useLayoutEffect, useState } from "react";
import { TestReads } from "@/lib/workspace-reads/testing";
import { installWidthQueries } from "@/lib/width-queries";
import { bridgeDefault } from "@/test/bridge-defaults";
import { ticketFor } from "./open-ticket/parts/ticket-fixture";
import { TicketList } from "./TicketList";

const tickets = [
  ticketFor("T-DS12", {
    title: "Review release checklist",
    status: "In progress",
  }),
  ticketFor("T-DS13", {
    title:
      "Publish release notes for the desktop client and review the upgrade procedure",
    availability: "Blocked",
    prerequisites: [
      {
        reference: "T-DS12",
        title: "Review release checklist",
        status: "In progress",
        unresolved: true,
        trashed: false,
      },
    ],
  }),
  ticketFor("T-DS1402", { title: "Prepare desktop build", status: "Done" }),
];

function installRows() {
  mockWindows("main");
  mockIPC((command, payload) => {
    const { reference } = (payload ?? {}) as { reference?: string };
    if (command === "show_ticket")
      return tickets.find((ticket) => ticket.reference === reference);
    return bridgeDefault(command, reference ? { reference } : {});
  });
  const stop = installWidthQueries(document.body);
  return () => {
    stop();
    clearMocks();
  };
}

function TicketRows({
  simple,
  selectable,
}: {
  simple: boolean;
  selectable: boolean;
}) {
  useLayoutEffect(installRows, []);
  const [selected, setSelected] = useState<string | null>(null);
  const [bulk, setBulk] = useState<string[]>([]);
  return (
    <TestReads>
      <div className="ticket-list mx-auto w-full max-w-3xl">
        <TicketList
          tickets={tickets}
          simple={simple}
          selected={selected}
          onOpen={setSelected}
          selectable={selectable}
          bulkSelection={selectable ? bulk : []}
          onToggle={(reference) =>
            setBulk(
              bulk.includes(reference)
                ? bulk.filter((item) => item !== reference)
                : [...bulk, reference],
            )
          }
          onSelectMany={(references) =>
            setBulk([...new Set([...bulk, ...references])])
          }
          scope={{
            plans: [],
            projects: [],
            showPlan: false,
            showProject: false,
          }}
        />
        <output className="text-sm text-muted-foreground">
          {selected && "Opened " + selected}
          {selectable && bulk.length > 0 && " Selected " + bulk.join(", ")}
        </output>
      </div>
    </TestReads>
  );
}

const meta = {
  title: "Product Components/Ticket rows",
  component: TicketRows,
  tags: ["autodocs"],
  parameters: {
    layout: "padded",
    docs: {
      description: {
        component:
          "Use TicketList to browse and select tickets. Compact ledger rows are 39px and show the blocker under the title when the pane narrows. Detailed rows add a line of context. Move with the arrow keys, press Enter to open a ticket or Space to toggle its bulk selection. Keep the open ticket separate from checked rows. [Source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/tickets/TicketList.tsx) · [List checks](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/tickets/TicketList.test.tsx) · [Filtered list](./?path=/story/product-examples-tickets--filtered-list)",
      },
    },
  },
  args: { simple: true, selectable: true },
} satisfies Meta<typeof TicketRows>;
export default meta;
export const List: StoryObj<typeof meta> = {
  tags: [
    "canonical",
    "manifest",
    "intent-ticket-row",
    "intent-ticket-list",
    "intent-bulk-selection",
    "check:apps/desktop/src/features/tickets/TicketList.test.tsx",
  ],
};
