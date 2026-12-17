import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { StatusLineBoundary, StatusLineRegion } from "./status-line";
import { useStatusLine } from "./use-status-line";
import { Button } from "./button";

function Report({ fail }: { fail: boolean }) {
  const [removed, setRemoved] = useState(false);
  const line = useStatusLine();
  function restore() {
    setRemoved(false);
    line.show({ message: "Restored Weekly review" });
  }
  function remove() {
    setRemoved(true);
    line.show({ message: "Removed Weekly review", undo: restore });
  }
  function attempt() {
    if (!fail) return remove();
    line.show({
      tone: "error",
      message: "Couldn’t remove Weekly review",
      action: { label: "Retry", run: remove },
    });
  }
  return (
    <div className="flex flex-wrap items-center justify-between gap-2 text-sm">
      {removed ? "No reports left" : "Weekly review"}
      <Button size="sm" variant="outline" onClick={removed ? restore : attempt}>
        {removed ? "Restore report" : "Remove report"}
      </Button>
    </div>
  );
}
function Pane({ fail }: { fail: boolean }) {
  return (
    <div className="relative min-h-32 w-md max-w-full">
      <StatusLineBoundary>
        <StatusLineRegion inside>
          <Report fail={fail} />
        </StatusLineRegion>
      </StatusLineBoundary>
    </div>
  );
}

const meta = {
  title: "Components/Status line",
  component: Pane,
  subcomponents: { StatusLineBoundary, StatusLineRegion },
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component:
          "Required — scope feedback to the affected pane. One outcome replaces the previous one. Default — Undo allows ten seconds and focus pauses the clock. Failures stay until dismissed or retried. Try the keyboard action, then Escape to dismiss. [Source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/status-line.tsx) · [Related example](./?path=/story/components-failures-and-alerts--load-failure)",
      },
    },
  },
  args: { fail: false },
} satisfies Meta<typeof Pane>;
export default meta;
type Story = StoryObj<typeof meta>;
export const Undo: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-status-line",
    "intent-undo",
    "intent-transient-feedback",
  ],
};
export const Retry: Story = { args: { fail: true } };
