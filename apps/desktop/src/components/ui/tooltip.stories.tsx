import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { Button } from "./button";
import { Tooltip } from "./tooltip";
function PinAction({
  side,
  content,
}: {
  side: "top" | "bottom" | "left" | "right";
  content: string;
}) {
  const [pinned, setPinned] = useState(false);
  return (
    <Tooltip
      content={pinned ? "Restore the original list order" : content}
      side={side}
    >
      <Button size="sm" variant="outline" onClick={() => setPinned(!pinned)}>
        {pinned ? "Unpin report" : "Pin report"}
      </Button>
    </Tooltip>
  );
}

const meta = {
  title: "Components/Overlays/Tooltip",
  component: PinAction,
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component: [
          "Use a short hint to clarify a control. Keep the action readable without the hint. Use IconButton to name an icon-only trigger.",
          "Hover or Tab to the button. Escape hides the hint. The side control sets the preferred edge. Long values wrap in available space. Put interactive content in a Popover and keep essential explanations on screen.",
          "[Tooltip source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/tooltip.tsx) · [Production example](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/app/WorkspaceBand.tsx)",
        ].join("\n\n"),
      },
    },
  },
  args: { side: "top", content: "Keep this report at the top of the list" },
  argTypes: {
    side: {
      control: "inline-radio",
      options: ["top", "right", "bottom", "left"],
    },
  },
} satisfies Meta<typeof PinAction>;
export default meta;
type Story = StoryObj<typeof meta>;
export const Hint: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-tooltip",
    "intent-keyboard-hint",
    "intent-hover-label",
  ],
};
export const Below: Story = { args: { side: "bottom" } };
