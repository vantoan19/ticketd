import type { Meta, StoryObj } from "@storybook/react-vite";
import { ReleaseBoard } from "./ReleaseBoard";
import { contentStates, readGuidance } from "./content-states";

const meta = {
  title: "Layout Patterns/Board",
  component: ReleaseBoard,
  tags: ["autodocs"],
  args: { initial: "ready" },
  argTypes: contentStates,
  parameters: {
    docs: {
      description: {
        component: [
          "Use a board to compare work by status. Required — label each lane in text, support the same move without dragging, and cancel without changing order. The board scrolls horizontally. Each lane scrolls vertically below its heading.",
          "Default — share available space between 220–320px columns. Drag onto another lane to change status. Variation — this local planning example also supports manual order inside a lane. Use that only for collections with an explicit order.",
          "Space picks up or drops the focused card. Arrow keys preview its destination. Escape restores the original order and focus. Reverse direction before the other cards finish gliding to interrupt the transition. Reduced motion follows the desktop setting.",
          readGuidance,
          "[Board layout](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/tickets/TicketBoard.tsx) · [Row motion](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/row-motion.ts)",
        ].join("\n\n"),
      },
    },
  },
} satisfies Meta<typeof ReleaseBoard>;
export default meta;
type Story = StoryObj<typeof meta>;
export const Rearrange: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-board",
    "intent-drag-and-drop",
    "intent-reorder",
    "intent-interrupt-motion",
  ],
};
export const Refreshing: Story = { args: { initial: "refreshing" } };
