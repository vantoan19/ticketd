import type { Meta, StoryObj } from "@storybook/react-vite";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { useLayoutEffect, useState } from "react";
import { ticketFor } from "./open-ticket/parts/ticket-fixture";
import { TicketPicker } from "./TicketPicker";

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
    if (command === "search_tickets" && query) {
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
  const [selected, setSelected] = useState<string[]>([]);
  return (
    <div className="w-96 max-w-full">
      <TicketPicker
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
      <output className="text-sm text-muted-foreground">
        {selected.length
          ? "Selected " + selected.join(", ")
          : "Try release or T-DS12"}
      </output>
    </div>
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
          "Use TicketPicker for ticket-only searches in a dialog or popover. Type **T-DS12** to see the exact ticket ahead of a title mentioning it. Use the arrow keys and Enter to toggle results. Keep checked references in the caller for multiple picks. For a single pick, omit selected and close on pick. [Source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/tickets/TicketPicker.tsx)",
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
