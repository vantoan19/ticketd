import type { Meta, StoryObj } from "@storybook/react-vite";
import { Bot, MessageSquare } from "lucide-react";
import { useRef, useState } from "react";
import { DialogShell } from "@/components/ui/dialog-shell";
import { Timeline, CommentRow, EventRow } from "@/components/ui/timeline";
import { DetailsChip } from "./Activity";
import { statusIcons } from "./status-icons";

function ActivitySample({
  agent,
  attached,
  trashed,
  presentation,
}: {
  agent: boolean;
  attached: boolean;
  trashed: boolean;
  presentation: "chip" | "strip";
}) {
  const [open, setOpen] = useState(false);
  const trigger = useRef<HTMLElement | null>(null);
  const heading = "Release checklist";
  const author = agent ? "Codex" : "You";
  return (
    <div className="mx-auto max-w-2xl">
      <Timeline aria-label="Activity">
        <CommentRow
          icon={agent ? Bot : MessageSquare}
          header={<strong>{author}</strong>}
          label={agent ? "Update by Codex" : "Update by you"}
          time="10:12"
        >
          <p>Keyboard checks passed. The release notes are ready for review.</p>
          <DetailsChip
            info={{ heading, attached, trashed }}
            presentation={presentation}
            open={() => {
              const current = document.activeElement;
              trigger.current = current instanceof HTMLElement ? current : null;
              setOpen(true);
            }}
          />
        </CommentRow>
        <EventRow icon={statusIcons["In review"]} time="10:10">
          Moved from In progress to In review
        </EventRow>
      </Timeline>
      <DialogShell
        open={open}
        onOpenChange={setOpen}
        title={heading}
        description={trashed ? "In Trash" : "Release readiness"}
        returnFocus={trigger}
        primaryLabel={null}
        cancelLabel="Close"
        blockedReason={null}
        onSubmit={() => setOpen(false)}
      >
        <p>
          Verify the tab order, check focus after closing a document, and read
          the release notes.
        </p>
      </DialogShell>
    </div>
  );
}

const meta = {
  title: "Product Components/Activity",
  component: ActivitySample,
  tags: ["autodocs"],
  args: { agent: true, attached: true, trashed: false, presentation: "chip" },
  argTypes: {
    presentation: { control: "inline-radio", options: ["chip", "strip"] },
  },
  parameters: {
    docs: {
      description: {
        component: [
          "Compose Activity with a CommentRow for an authored update and an EventRow for a recorded change. Use the author’s name and a complete sentence so readers can distinguish them without the icons.",
          "Use DetailsChip for the update’s details or an attached Document. Tab to it and press Enter or Space. This example opens a local preview. Escape returns to the chip. Keep the conclusion in the update so the attachment is optional reading.",
          "Ticket and Plan Activity share this control. For the result of a check and its prior versions, use Evidence.",
          "[Activity source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/tickets/Activity.tsx) · [Plan Activity](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/plans/record/PlanActivity.tsx)",
        ].join("\n\n"),
      },
    },
  },
} satisfies Meta<typeof ActivitySample>;
export default meta;
type Story = StoryObj<typeof meta>;
export const ReviewUpdate: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-activity",
    "intent-update",
    "intent-details-chip",
  ],
};
export const DocumentInTrash: Story = {
  args: { agent: false, attached: false, trashed: true, presentation: "strip" },
};
