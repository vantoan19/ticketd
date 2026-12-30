import type { Meta, StoryObj } from "@storybook/react-vite";
import { useId, useState } from "react";
import { SegmentedControl } from "./segmented-control";
import { Button } from "./button";
import {
  Appear,
  Arrival,
  CrossfadeText,
  DrawnPath,
  Expand,
  Glide,
  Presence,
  Shimmer,
} from "./motion";

function Details({ pending }: { pending: boolean }) {
  const [open, setOpen] = useState(false);
  const id = useId();
  return (
    <div className="grid w-72 max-w-full gap-2 text-sm">
      <div className="flex flex-wrap items-center justify-between gap-2">
        {pending ? (
          <Shimmer>Reviewing</Shimmer>
        ) : (
          <span className="flex items-center gap-1">
            <svg
              className="size-4"
              viewBox="0 0 16 16"
              fill="none"
              stroke="currentColor"
              aria-hidden="true"
            >
              <DrawnPath d="M2 8l4 4 8-8" />
            </svg>
            Reviewed
          </span>
        )}
        <Button
          size="sm"
          variant="outline"
          aria-controls={id}
          aria-expanded={open}
          onClick={() => setOpen(!open)}
        >
          <CrossfadeText>
            {open ? "Hide details" : "Show details"}
          </CrossfadeText>
        </Button>
      </div>
      <Expand open={open}>
        <div id={id} className="relative isolate p-2">
          {open && <Arrival at={id} />}
          {pending
            ? "Checking the summary."
            : "The summary matches the report."}
        </div>
      </Expand>
    </div>
  );
}

function Stages() {
  const [stage, setStage] = useState("Draft");
  return (
    <div className="grid gap-3 text-sm">
      <SegmentedControl
        aria-label="Review stage"
        value={stage}
        onValueChange={setStage}
        options={[
          { value: "Draft", label: "Draft" },
          { value: "Review", label: "Review" },
        ]}
      />{" "}
      <Presence>
        {stage === "Review" && <Appear key="review">Ready for review</Appear>}
      </Presence>
    </div>
  );
}

const meta = {
  title: "Components/Motion",
  component: Details,
  subcomponents: {
    Expand,
    CrossfadeText,
    Appear,
    Arrival,
    DrawnPath,
    Shimmer,
    Glide,
  },
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component:
          "Required — keep every outcome readable with reduced motion enabled. Use production motion tokens. Default — toggle details with Enter, then reverse mid-transition. Closed content stays inert. Flexible — use a shimmer only while work is live. The Catalog provides MotionProvider. [Source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/motion.tsx) · [Related example](./?path=/story/components-timeline--activity)",
      },
    },
  },
  args: { pending: false },
} satisfies Meta<typeof Details>;
export default meta;
type Story = StoryObj<typeof meta>;
export const Disclosure: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-motion",
    "intent-expand",
    "intent-reduced-motion",
    "intent-crossfade",
  ],
};
export const Pending: Story = {
  args: { pending: true },
  parameters: {
    docs: {
      description: {
        story:
          "The moving band keeps the Reviewing label readable on light and dark paper. With reduced motion, the label stays still.",
      },
    },
  },
};
export const ChangeStage: Story = { render: () => <Stages /> };
