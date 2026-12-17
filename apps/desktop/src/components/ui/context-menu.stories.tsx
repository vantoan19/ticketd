import type { Meta, StoryObj } from "@storybook/react-vite";
import { ArrowUpRight, Columns2 } from "lucide-react";
import { Button } from "./button";
import { ContextMenuItem } from "./context-menu";
import { ContextMenuTarget } from "./context-menu-target";
import { RecordChipMenu } from "./record-link-menu";
import { StatusLineBoundary, StatusLineRegion } from "./status-line";
import { useStatusLine } from "./use-status-line";

function Records() {
  const line = useStatusLine();
  const report = () => line.show({ message: "Opened Weekly review" });
  const ticket = () => line.show({ message: "Opened T-DS12" });
  const beside = () =>
    line.show({ message: "Opened T-DS12 beside Weekly review" });
  return (
    <div className="grid gap-3 text-sm">
      <p className="text-muted-foreground">
        Right-click a record or focus it and press Shift+F10.
      </p>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <ContextMenuTarget
          label="Weekly review actions"
          menu={() => (
            <>
              <ContextMenuItem onSelect={report}>
                <ArrowUpRight aria-hidden /> Open report
              </ContextMenuItem>
              <ContextMenuItem onSelect={beside}>
                <Columns2 aria-hidden /> Open linked ticket beside
              </ContextMenuItem>
            </>
          )}
        >
          <Button variant="ghost" size="sm" onClick={report}>
            Weekly review
          </Button>
        </ContextMenuTarget>
        <RecordChipMenu
          label="T-DS12 actions"
          reference="T-DS12"
          markdown="ticketd://ticket/T-DS12"
          onOpen={ticket}
          onOpenBeside={beside}
        >
          <Button variant="outline" size="sm" onClick={ticket}>
            T-DS12
          </Button>
        </RecordChipMenu>
      </div>
    </div>
  );
}

const meta = {
  title: "Components/Overlays/ContextMenu",
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component:
          "Use ContextMenuTarget for record actions and RecordChipMenu for a link within a record. Right-click or press Shift+F10 on either control. Use arrow keys and Enter to choose, or Escape to dismiss. The status line simulates opening a record. Copy actions write the example text to the clipboard.",
      },
    },
  },
} satisfies Meta;
export default meta;

export const LinkedTicket: StoryObj<typeof meta> = {
  tags: [
    "canonical",
    "manifest",
    "intent-context-menu",
    "intent-context-menu-target",
    "intent-record-link-menu",
    "intent-right-click",
  ],
  render: () => (
    <div className="relative min-h-48 w-sm max-w-full">
      <StatusLineBoundary>
        <StatusLineRegion inside>
          <Records />
        </StatusLineRegion>
      </StatusLineBoundary>
    </div>
  ),
};
