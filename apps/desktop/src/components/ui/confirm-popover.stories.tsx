import { useState } from "react";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { DesktopIcon } from "./desktop-icon";
import { Button } from "./button";
import { ConfirmPopover } from "./confirm-popover";

function LinkConfirmation({ destructive }: { destructive: boolean }) {
  const [open, setOpen] = useState(false);
  const [done, setDone] = useState(false);
  const action = destructive ? "Remove link" : "Pin link";
  return (
    <div className="flex flex-col items-center gap-2">
      <ConfirmPopover
        open={open}
        onOpenChange={(next) => {
          setOpen(next);
          if (next) setDone(false);
        }}
        trigger={
          <Button size="sm" variant="outline">
            {action}
          </Button>
        }
        title={action + "?"}
        description={
          destructive
            ? "Release notes will leave this list. The document stays in the workspace."
            : "Release notes will appear first in this list."
        }
        icon={<DesktopIcon name={destructive ? "Unlink" : "Pin"} size={14} />}
        confirmVariant={destructive ? "destructive" : "default"}
        confirmLabel={action}
        onConfirm={() => {
          setDone(true);
          setOpen(false);
        }}
      />
      {done && (
        <span role="status">
          {destructive ? "Link removed" : "Link pinned"}
        </span>
      )}
    </div>
  );
}

const meta = {
  title: "Components/Overlays/ConfirmPopover",
  component: LinkConfirmation,
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component:
          "Ask one local question next to its trigger. Describe the consequence and keep Cancel visible. Destructive actions focus Cancel. A reversible action can focus confirmation instead. Escape returns to the trigger. Use DialogShell for a decision that needs context or fields. [ConfirmPopover source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/confirm-popover.tsx) · [Linked work](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/tickets/LinkedWork.tsx)",
      },
    },
  },
  args: { destructive: true },
} satisfies Meta<typeof LinkConfirmation>;
export default meta;
type Story = StoryObj<typeof meta>;

export const Remove: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-confirm-removal",
    "intent-destructive-confirmation",
  ],
};
export const PinLink: Story = { args: { destructive: false } };
