import { useState } from "react";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { StepOutcomes } from "./StepOutcomes";
import type { Step } from "./steps";

const fixing: Step = {
  id: "fixing",
  key: "fixing",
  name: "Ready for Agent",
  kind: "In progress",
  color: "teal",
  default: true,
  tickets: 0,
};
const done: Step = {
  ...fixing,
  id: "done",
  key: "done",
  name: "Done",
  kind: "Done",
  color: "green",
};
const review: Step = {
  ...fixing,
  id: "review",
  key: "review",
  name: "Human review",
  kind: "In review",
  color: "purple",
  only_outcomes: true,
  outcomes: [
    { id: "accept", name: "Accept", to: { kind: "step", id: done.key } },
    {
      id: "change",
      name: "Changes requested",
      to: { kind: "step", id: fixing.key },
    },
  ],
};

const meta = {
  title: "Workflow/Step Outcomes",
  component: StepOutcomes,
  tags: ["autodocs"],
  args: {
    item: review,
    steps: [fixing, review, done],
    busy: false,
    save: () => {},
  },
  parameters: {
    docs: {
      description: {
        component:
          "Give each outcome a distinct name and select where it leads. Long destination names wrap, and the row menus let you reorder outcomes. Save the ordered list and the movement rule together.",
      },
    },
  },
} satisfies Meta<typeof StepOutcomes>;
export default meta;
type Story = StoryObj<typeof meta>;

export const PersonReview: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-workflow-outcomes",
    "intent-edit-outcomes",
    "intent-only-move-where-outcomes-lead",
  ],
  render: function EditableOutcomes(args) {
    const [item, setItem] = useState(args.item);
    return (
      <div className="w-full max-w-92">
        <StepOutcomes
          {...args}
          item={item}
          save={(entries, saved) => {
            setItem((previous) => ({ ...previous, ...entries }));
            saved();
          }}
        />
      </div>
    );
  },
};
