import type { Meta, StoryObj } from "@storybook/react-vite";
import { Navigation } from "./Navigation";
const meta = {
  title: "Interaction Patterns/Navigation",
  component: Navigation,
  tags: ["autodocs"],
  args: { stacked: false, view: "list" },
  parameters: {
    layout: "fullscreen",
    controls: { include: ["stacked"] },
    docs: {
      story: { inline: false, height: "560px" },
      description: {
        component: [
          "**Required** — Keep query, filters, ordering, scroll and focus when returning from a detail. If the row has left the results, focus the search field.",
          "**Default** — Search for **release**, filter to Todo and sort by Title. Move with the arrow keys, press Enter to open the focused row and Back to return. Escape clears a search. Space selects a ticket for a bulk action. Shift and the arrow keys extend a range.",
          "**Flexible** — Use stacked to try the single-pane path on a wide display. The automatic view follows the available panel width. [Compare layouts](./?path=/story/layout-patterns-navigation--application-shell)",
          "[Navigation rules](https://github.com/vantoan19/ticketd/blob/main/docs/design/layout-and-motion.md) · [Ticket list](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/tickets/TicketList.tsx)",
        ].join("\n\n"),
      },
    },
  },
} satisfies Meta<typeof Navigation>;
export default meta;
export const Browse: StoryObj<typeof meta> = {
  tags: [
    "canonical",
    "manifest",
    "intent-search",
    "intent-filter",
    "intent-sort",
    "intent-back",
    "intent-preserve-state",
    "intent-keyboard-focus",
  ],
};

/** Mark the checked rows done together. Clear cancels selection without changing ticket status. A new search or status filter clears the selection to prevent hidden changes. */
export const BulkSelection: StoryObj<typeof meta> = {
  args: { view: "bulk" },
  tags: [
    "canonical",
    "manifest",
    "intent-selection",
    "intent-bulk-actions",
    "intent-bulk-selection",
  ],
};
