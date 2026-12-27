import type { Meta, StoryObj } from "@storybook/react-vite";
import type { PlanCounts } from "@/lib/api/plans";
import { PlanRing, PlanSplitBar } from "./PlanProgress";

function PlanSummary({
  name,
  counts,
  size,
  summary,
}: {
  name: string;
  counts: PlanCounts;
  size: 16 | 20;
  summary: boolean;
}) {
  const { done, in_review, in_progress, todo } = counts;
  return (
    <div className="grid max-w-md gap-2">
      <div className="flex items-center gap-2">
        <PlanRing counts={counts} size={size} name={name} />
        <strong>{name}</strong>
      </div>
      <PlanSplitBar
        decorative
        counts={counts}
        name={name}
        {...(summary ? { variant: "summary" as const } : {})}
      />
      <p>
        {done + in_review + in_progress + todo === 0
          ? "No countable tickets"
          : `${done} done · ${in_review} in review · ${in_progress} in progress · ${todo} todo`}
      </p>
    </div>
  );
}

const empty = {
  todo: 0,
  in_progress: 0,
  in_review: 0,
  done: 0,
  canceled: 0,
  duplicate: 0,
};
const meta = {
  title: "Product Components/Plan progress",
  component: PlanSummary,
  tags: ["autodocs"],
  args: {
    name: "Release readiness",
    size: 20,
    summary: true,
    counts: {
      todo: 2,
      in_progress: 1,
      in_review: 1,
      done: 3,
      canceled: 2,
      duplicate: 1,
    },
  },
  argTypes: {
    size: { control: "inline-radio", options: [16, 20] },
    counts: { control: "object" },
  },
  parameters: {
    docs: {
      description: {
        component: [
          "Use PlanRing in a compact row and PlanSplitBar for a wider summary. Feed both the full Plan counts, even when a Ticket filter is active.",
          "Done, In review, In progress and Todo count toward completion. Moving combines In review and In progress. Exclude Canceled and Duplicate. A Plan with no countable work has an empty track.",
          "These are read-only indicators. Keep the breakdown visible, name the ring and mark the second indicator decorative to avoid a repeated announcement. For one Ticket use StatusIcon.",
          "[Plan progress source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/plans/PlanProgress.tsx)",
        ].join("\n\n"),
      },
    },
  },
} satisfies Meta<typeof PlanSummary>;
export default meta;
type Story = StoryObj<typeof meta>;
export const UnderReview: Story = {
  args: { size: 16 },
  tags: [
    "canonical",
    "manifest",
    "intent-plan-ring",
    "intent-plan-progress",
    "intent-plan-split-bar",
  ],
};
export const NoCountableWork: Story = {
  args: { counts: { ...empty, canceled: 1, duplicate: 2 } },
};
export const Complete: Story = {
  args: { counts: { ...empty, done: 7 }, size: 16, summary: false },
};
