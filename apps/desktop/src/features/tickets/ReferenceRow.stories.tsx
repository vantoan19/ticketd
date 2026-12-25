import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { ReferenceRow } from "./ReferenceRow";
import "./linked-work.css";

function LinkedTicket({ density }: { density: "list" | "rail" }) {
  const [opened, setOpened] = useState("");
  return (
    <div className={density === "rail" ? "w-64" : "w-128 max-w-full"}>
      <ul className="reference-rows">
        <ReferenceRow
          reference="T-DS12"
          title="Review release checklist"
          status="In progress"
          caption="In progress"
          density={density}
          onOpen={() => setOpened("T-DS12")}
        />
        <ReferenceRow
          reference="T-DS1302"
          title="Publish release notes for the desktop and mobile clients"
          status="Todo"
          caption="Todo"
          density={density}
          onOpen={() => setOpened("T-DS1302")}
        />
      </ul>
      <output className="text-sm text-muted-foreground">
        {opened && "Opened " + opened}
      </output>
    </div>
  );
}

const meta = {
  title: "Product Components/Reference row",
  component: LinkedTicket,
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component:
          "Use ReferenceRow for linked tickets and subtickets. Choose list in the reading column or rail for compact relationships. Tab to a title and press Enter to open the ticket. Keep the status accessible even when the rail hides its caption. Use TicketList for bulk selection. [Source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/tickets/ReferenceRow.tsx)",
      },
    },
  },
  args: { density: "list" },
  argTypes: { density: { control: "radio", options: ["list", "rail"] } },
} satisfies Meta<typeof LinkedTicket>;
export default meta;
type Story = StoryObj<typeof meta>;
export const Linked: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-reference-row",
    "intent-linked-ticket",
  ],
};
export const Rail: Story = { args: { density: "rail" } };
