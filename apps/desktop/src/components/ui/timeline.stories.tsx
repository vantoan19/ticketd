import type { Meta, StoryObj } from "@storybook/react-vite";
import { FileText, MessageSquare, Pencil, UserPlus } from "lucide-react";
import {
  Timeline,
  EventRow,
  EventGroup,
  CommentRow,
  SpineRow,
} from "./timeline";
import { Time } from "./time";

function History({
  format,
  compact,
}: {
  format: "sentence" | "compact" | "ago";
  compact: boolean;
}) {
  const changed = <Time value="2026-05-05T10:15:00Z" format={format} />;
  const posted = <Time value="2026-05-05T11:00:00Z" format={format} />;
  return (
    <div className="w-lg max-w-full">
      {compact ? (
        <Timeline variant="spine">
          <SpineRow icon={UserPlus} time={changed}>
            Added a reviewer
          </SpineRow>
          <SpineRow icon={FileText} time={posted}>
            Published the weekly report
          </SpineRow>
        </Timeline>
      ) : (
        <Timeline>
          <EventGroup icon={Pencil} summary="2 changes" time={changed} chevron>
            <EventRow icon={Pencil}>Renamed the weekly report</EventRow>
            <EventRow icon={UserPlus}>Added a reviewer</EventRow>
          </EventGroup>
          <CommentRow
            icon={MessageSquare}
            label="Update from Sam"
            header="Sam"
            time={posted}
          >
            <p className="text-sm">
              The summary now includes the previous quarter so reviewers can
              check how the release changed the trend.
            </p>
          </CommentRow>
        </Timeline>
      )}
    </div>
  );
}

const meta = {
  title: "Components/Timeline",
  component: History,
  subcomponents: { Timeline, EventRow, EventGroup, CommentRow, SpineRow, Time },
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component:
          "Required — keep authored updates separate from recorded changes. Use Enter or Space to expand the group. Default — focus the timestamp for exact local time. Keep that focus target outside interactive rows. Flexible — use the spine for compact events. [Source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/timeline.tsx) · [Related example](./?path=/story/components-progress-and-status--completion)",
      },
    },
  },
  args: { format: "compact", compact: false },
  argTypes: {
    format: { control: "select", options: ["sentence", "ago", "compact"] },
  },
} satisfies Meta<typeof History>;
export default meta;
type Story = StoryObj<typeof meta>;
export const Activity: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-timeline",
    "intent-time",
    "intent-event-history",
  ],
};
export const Spine: Story = { args: { compact: true } };
