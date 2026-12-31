import type { Meta, StoryObj } from "@storybook/react-vite";
import { useRef, useState } from "react";
import { StatusLineBoundary, StatusLineRegion } from "./status-line";
import { useStatusLine } from "./use-status-line";
import { Button } from "./button";

function Report({ fail }: { fail: boolean }) {
  const [removed, setRemoved] = useState(false);
  const failedUndo = useRef(0);
  const line = useStatusLine();
  function restore() {
    setRemoved(false);
    line.show({ message: "Restored Weekly review" });
  }
  function remove() {
    setRemoved(true);
    failedUndo.current = 0;
    line.show({
      message: "Removed Weekly review",
      undo: () => {
        if (fail && failedUndo.current++ < 2) {
          throw { code: "workspace_locked", message: "Synthetic write lock" };
        }
        restore();
      },
    });
  }
  return (
    <div className="flex flex-wrap items-center justify-between gap-2 text-sm">
      {removed ? "No reports left" : "Weekly review"}
      <Button size="sm" variant="outline" onClick={removed ? restore : remove}>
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
          "Required — scope feedback to the affected pane and show one outcome. Undo allows ten seconds, and focus pauses the clock. In Retry, remove the report and use Enter on Undo. After two failures, retry to restore the report or press Escape to return to the originating control. [Source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/status-line.tsx) · [Related example](./?path=/story/components-failures-and-alerts--load-failure)",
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

function RecoveryReport({ background = false }: { background?: boolean }) {
  const line = useStatusLine();
  return (
    <Button
      size="sm"
      variant="outline"
      onClick={() =>
        line.show({
          tone: "error",
          wrap: true,
          whenIdle: background,
          message: background
            ? "Quit and restart ticketd. The source program may still be running."
            : "Source replaced. Connections and Tickets kept. Quit and restart ticketd. The old program may still be running.",
          details: "Synthetic shutdown deadline elapsed",
        })
      }
    >
      {background ? "Warn in background" : "Show recovery"}
    </Button>
  );
}

export const Recovery: Story = {
  render: () => (
    <div className="relative min-h-40 w-xs max-w-full">
      <StatusLineRegion inside>
        <div className="flex flex-wrap gap-2">
          <RecoveryReport />
          <RecoveryReport background />
        </div>
      </StatusLineRegion>
    </div>
  ),
  parameters: {
    docs: {
      description: {
        story:
          "Choose Show recovery, then Warn in background. The first message and its Details stay available until you dismiss it. The background warning then appears once.",
      },
    },
  },
  tags: ["canonical", "manifest", "intent-recovery", "intent-details"],
};
