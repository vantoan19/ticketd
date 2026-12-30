import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { RecordLink } from "./record-link";
import { Reference } from "./reference";

function TicketMention({
  gone,
  variant,
}: {
  gone: boolean;
  variant: "context" | "row" | "result" | "prose";
}) {
  const [opened, setOpened] = useState(false);
  return (
    <div className="grid gap-2">
      <p>
        Follow up on{" "}
        <RecordLink
          reference="T-DS12"
          variant={variant}
          gone={gone}
          onClick={() => setOpened(true)}
        >
          {gone ? "(unavailable)" : "Review release checklist"}
        </RecordLink>
        .
      </p>
      <p className="text-sm text-muted-foreground">
        Source commit <Reference>4f2a9c1</Reference>
      </p>
      <output>{opened && !gone ? "Opened T-DS12" : ""}</output>
    </div>
  );
}

const meta = {
  title: "Product Components/Record link",
  component: TicketMention,
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component:
          "Use RecordLink to open a record from prose, a structured row, a result with its own icon and metadata, or a compact context trail. Tab to the link and press Enter. Use Reference alone for a read-only identifier. Keep missing records readable with gone to avoid an inert button. [RecordLink source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/record-link.tsx) · [Reference source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/reference.tsx)",
      },
    },
  },
  args: { gone: false, variant: "prose" },
  argTypes: {
    variant: {
      control: "radio",
      options: ["prose", "row", "result", "context"],
    },
  },
} satisfies Meta<typeof TicketMention>;
export default meta;
type Story = StoryObj<typeof meta>;
export const Inline: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-record-link",
    "intent-reference",
    "intent-ticket-link",
  ],
};
export const Missing: Story = { args: { gone: true } };
