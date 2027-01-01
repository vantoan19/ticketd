import type { Meta, StoryObj } from "@storybook/react-vite";
import { StatusIcon } from "./StatusIcon";
import { ticketStatuses } from "@/lib/statuses";
const meta = {
  title: "Product Components/Status",
  component: StatusIcon,
  tags: ["autodocs"],
  args: { status: "In review", size: 16 },
  argTypes: {
    status: { control: "select", options: [...ticketStatuses] },
    size: { control: "inline-radio", options: [14, 16, 20] },
    className: { table: { disable: true } },
    decorative: { control: false },
  },
  parameters: {
    docs: {
      description: {
        component: [
          "Use StatusIcon for a Ticket’s latest state. Pair it with the status text in a row or picker. Canceled and Duplicate have distinct glyphs because neither means Done.",
          "Set decorative when the word is next to the glyph. A standalone icon uses the named status or kind as its accessible name. Pass the named status as own to keep its color and name wherever the kind decides the shape. The icon is static. Put activation and keyboard focus on the containing control.",
          "Change the status in Standalone to see the transition. For progress across several Tickets, use PlanRing or PlanSplitBar.",
          "[StatusIcon source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/tickets/StatusIcon.tsx)",
        ].join("\n\n"),
      },
    },
  },
} satisfies Meta<typeof StatusIcon>;
export default meta;
type Story = StoryObj<typeof meta>;
export const Comparison: Story = {
  args: { size: 14, own: { name: "Fixing", color: "teal" } },
  tags: [
    "canonical",
    "manifest",
    "intent-status",
    "intent-status-icon",
    "intent-ticket-status",
  ],
  parameters: { controls: { include: ["size", "own"] } },
  render: ({ own, size = 16 }) => (
    <ul aria-label="Ticket statuses" className="grid gap-3">
      {ticketStatuses.map((status) => (
        <li key={status} className="flex items-center gap-2">
          <StatusIcon status={status} size={size} decorative />
          {status}
        </li>
      ))}
      {own && (
        <li className="flex items-center gap-2">
          <StatusIcon status="In progress" size={size} own={own} decorative />
          {own.name}
        </li>
      )}
    </ul>
  ),
};
export const Standalone: Story = {};

export const NamedStatus: Story = {
  args: {
    status: "In progress",
    own: { name: "Fixing", color: "teal" },
  },
};
