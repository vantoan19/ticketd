import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { FileText } from "lucide-react";
import { Button } from "./button";
import { Progress, ProgressKey } from "./progress";
import { Skeleton } from "./skeleton";
import { StatusLabel } from "./status-label";
import { StatusDot, type StatusDotTone } from "./status-dot";
import { Count } from "./count";

function ReviewProgress({
  value,
  rounded,
}: {
  value: number;
  rounded: boolean;
}) {
  return (
    <div className="grid gap-3 text-sm">
      <div className="flex flex-wrap items-center gap-2" role="status">
        <StatusLabel tone={value === 4 ? "positive" : "monitoring"}>
          {value === 4 ? "Complete" : "In review"}
        </StatusLabel>
        <Progress
          aria-label="Reports reviewed"
          value={value}
          max={4}
          {...(rounded && { variant: "rounded" as const })}
        />
        <span>{value} of 4 reviewed</span>
      </div>
      <div className="flex flex-wrap gap-3 text-xs">
        <ProgressKey segment="done">
          Reviewed <Count>{value}</Count>
        </ProgressKey>
        <ProgressKey segment="todo">
          Remaining <Count>{4 - value}</Count>
        </ProgressKey>
      </div>
    </div>
  );
}

const labels: Record<StatusDotTone, string> = {
  ready: "Ready",
  blocked: "Blocked",
  unread: "Unread",
  checked: "Checked",
  neutral: "Inactive",
  positive: "Connected",
  attention: "Needs attention",
  monitoring: "Monitoring",
};

const meta = {
  title: "Components/Progress and status",
  component: ReviewProgress,
  subcomponents: {
    Progress,
    ProgressKey,
    Skeleton,
    StatusLabel,
    StatusDot,
    Count,
  },
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component:
          "Required — name the bar and write its count beside it. Keep status words next to dots. Default — use a still Skeleton for a pending read and announce the group once. Reserve Ready and Blocked for tickets. [Source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/progress.tsx) · [Related example](./?path=/story/components-status-line--undo)",
      },
    },
  },
  args: { value: 2, rounded: false },
  argTypes: { value: { control: { type: "range", min: 0, max: 4, step: 1 } } },
} satisfies Meta<typeof ReviewProgress>;
export default meta;
type Story = StoryObj<typeof meta>;
export const Completion: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-progress",
    "intent-count",
    "intent-status-label",
    "intent-status-dot",
  ],
};
export const Complete: Story = { args: { value: 4, rounded: true } };
export const StatusWords: Story = {
  render: () => (
    <div className="grid grid-cols-2 gap-3">
      {Object.entries(labels).map(([tone, label]) => (
        <StatusLabel key={tone} tone={tone as StatusDotTone} size="caption">
          {label}
        </StatusLabel>
      ))}
    </div>
  ),
};
function LoadingReport() {
  const [loading, setLoading] = useState(true);
  return (
    <div className="grid w-72 max-w-full gap-3">
      <div role="status" className="flex items-center gap-3 text-sm">
        {loading ? (
          <Skeleton shape="circle" className="size-8" />
        ) : (
          <span className="grid size-8 place-items-center text-muted-foreground">
            <FileText className="size-4" aria-hidden />
          </span>
        )}
        <div className="grid gap-1">
          {loading ? "Loading reports…" : "Weekly release notes"}
          {loading ? (
            <Skeleton className="h-3 w-32" />
          ) : (
            <span className="text-xs text-muted-foreground">Design team</span>
          )}
        </div>
      </div>
      <Button
        variant="outline"
        size="sm"
        className="justify-self-start"
        onClick={() => setLoading(!loading)}
      >
        {loading ? "Finish loading" : "Reload"}
      </Button>
    </div>
  );
}

export const Loading: Story = {
  tags: ["canonical", "manifest", "intent-skeleton", "intent-loading"],
  render: () => <LoadingReport />,
};
