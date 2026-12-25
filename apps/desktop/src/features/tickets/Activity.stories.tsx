import type { Meta, StoryObj } from "@storybook/react-vite";
import { Bot, MessageSquare } from "lucide-react";
import { useRef, useState } from "react";
import { DialogShell } from "@/components/ui/dialog-shell";
import { Time } from "@/components/ui/time";
import { Timeline, CommentRow, EventRow } from "@/components/ui/timeline";
import { DetailsChip } from "./Activity";
import { LatestUpdateSpineNode } from "./LatestUpdate";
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
  const latest = useRef<HTMLElement>(null);
  const heading = "Release checklist";
  const author = agent ? "Codex" : "You";
  const report = {
    activity_id: "release-report",
    brief: {
      text: "Keyboard checks passed. The release notes are ready.",
      truncated: false,
    },
    reported_at: "2026-11-28T10:12:00Z",
    updated_at: "2026-11-28T10:12:00Z",
    editing_agent: agent ? author : null,
    supporting_document_id: null,
  };
  return (
    <div className="activity mx-auto max-w-2xl">
      <section
        ref={latest}
        aria-label="Latest update"
        tabIndex={-1}
        className="mb-4"
      >
        <h2>Latest update</h2>
        <p>{report.brief.text}</p>
      </section>
      <Timeline variant="spine" aria-label="Activity">
        <LatestUpdateSpineNode
          update={report}
          author={report.editing_agent}
          onJump={() => latest.current?.focus()}
        />
        <CommentRow
          icon={agent ? Bot : MessageSquare}
          header={<strong>{author}</strong>}
          label={agent ? "Update by Codex" : "Update by you"}
          time={<Time value="2026-11-28T10:10:00Z" format="compact" />}
        >
          <p>Added the release checklist and started verification.</p>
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
        <EventRow
          icon={statusIcons["In review"]}
          time={<Time value="2026-11-28T10:00:00Z" format="compact" />}
        >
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
          "Keep the latest report in the reading surface. The connected Activity list shows a link in its original position. Enter on that link moves focus back to the report. Use Time for an exact time on focus.",
          "Ticket replies open a draft beside the update being quoted. Escape keeps the draft and returns focus to Reply or its update menu.",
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
