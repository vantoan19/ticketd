import type { Meta, StoryObj } from "@storybook/react-vite";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { Plus } from "lucide-react";
import { Button } from "@/components/ui/button";
import { DialogShell } from "@/components/ui/dialog-shell";
import { useLayoutEffect, useRef, useState } from "react";
import { ticketFor } from "./open-ticket/parts/ticket-fixture";
import { TicketPicker } from "./TicketPicker";
import { DraftBlockerPicker } from "./DraftPropertyPicker";

const tickets = [
  ticketFor("T-DS9", { title: "Check dependencies for T-DS12" }),
  ticketFor("T-DS12", {
    title: "Review release checklist",
    status: "In progress",
  }),
  ticketFor("T-DS13", { title: "Publish release notes" }),
];

function installSearch() {
  mockIPC((command, payload) => {
    const { reference, query } = (payload ?? {}) as {
      reference?: string;
      query?: string;
    };
    if (command === "show_ticket") {
      const match = tickets.find((item) => item.reference === reference);
      if (match) return match;
      throw new Error("Ticket not found");
    }
    if (command === "search_tickets" && query !== undefined) {
      return tickets.filter((ticket) =>
        [ticket.reference, ticket.title].some((text) =>
          text.toLowerCase().includes(query.toLowerCase()),
        ),
      );
    }
    throw new Error("Unexpected catalog command " + command);
  });
  return () => clearMocks();
}

function LinkTickets({ rows }: { rows: number }) {
  useLayoutEffect(installSearch, []);
  const trigger = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const [added, setAdded] = useState<string[]>([]);
  const [selected, setSelected] = useState<string[]>([]);
  return (
    <section className="grid w-96 max-w-full gap-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="text-sm font-medium">Desktop release</h3>
        <Button
          ref={trigger}
          variant="outline"
          size="sm"
          onClick={() => setOpen(true)}
        >
          <Plus aria-hidden /> Add tickets
        </Button>
      </div>
      <output className="text-sm text-muted-foreground">
        {added.length ? added.join(", ") : "No tickets in this Plan"}
      </output>
      <DialogShell
        open={open}
        onOpenChange={setOpen}
        returnFocus={trigger}
        title="Add tickets to Desktop release"
        description="Try release or T-DS12. Press Enter to toggle a ticket."
        primaryLabel="Add tickets"
        blockedReason={selected.length ? null : "Choose tickets to add."}
        footerNote={`${selected.length} selected`}
        onCancel={() => setSelected([])}
        onSubmit={() => {
          setAdded([...added, ...selected]);
          setSelected([]);
          setOpen(false);
        }}
      >
        <TicketPicker
          accept={(ticket) => !added.includes(ticket.reference)}
          rows={rows}
          selected={selected}
          onPick={({ reference }) =>
            setSelected(
              selected.includes(reference)
                ? selected.filter((item) => item !== reference)
                : [...selected, reference],
            )
          }
        />
      </DialogShell>
    </section>
  );
}

const meta = {
  title: "Product Components/Ticket picker",
  component: LinkTickets,
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component:
          "Use TicketPicker for ticket-only searches in a dialog or popover. Choose Add tickets and type **T-DS12** to see the exact ticket ahead of a title mentioning it. Use the arrow keys and Enter to toggle results. Add tickets commits the selection. Escape keeps it for later and Cancel discards it. For a single pick, omit selected and close on pick. [Source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/tickets/TicketPicker.tsx)",
      },
    },
  },
  args: { rows: 6 },
  argTypes: { rows: { control: { type: "range", min: 2, max: 8 } } },
} satisfies Meta<typeof LinkTickets>;
export default meta;
export const Search: StoryObj<typeof meta> = {
  tags: ["canonical", "manifest", "intent-ticket-picker", "intent-find-ticket"],
};

function BlockedBy() {
  useLayoutEffect(installSearch, []);
  const [blockers, setBlockers] = useState<string[]>([]);
  return (
    <DraftBlockerPicker
      values={blockers}
      onChange={setBlockers}
      disabled={false}
    />
  );
}

export const Blockers: StoryObj<typeof meta> = {
  render: () => <BlockedBy />,
  tags: [
    "canonical",
    "manifest",
    "intent-add-blocker",
    "intent-blocked-by",
    "source:apps/desktop/src/features/tickets/DraftPropertyPicker.tsx",
    "check:apps/desktop/src/features/tickets/CreateTicketDialog.test.tsx",
  ],
  parameters: {
    docs: {
      description: {
        story:
          "Open **Blocked by** to see suggestions or type **T-DS12** to find a specific Ticket. Select a current match to add it to the draft. Change the search and choose a checked blocker to remove it. The draft owner saves the relationships when it creates the Ticket. [Draft picker source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/tickets/DraftPropertyPicker.tsx) · [New ticket checks](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/tickets/CreateTicketDialog.test.tsx)",
      },
    },
  },
};
