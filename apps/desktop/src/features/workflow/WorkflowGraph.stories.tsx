import type { Meta, StoryObj } from "@storybook/react-vite";
import "@/features/automations/automations.css";
import { WorkflowGraph } from "./WorkflowGraph";
import { workflowGraphLayout } from "./workflow-graph-layout";
import type { WorkflowRoutes } from "./workflow-routes";
import type { Step } from "./steps";
import "./workflow.css";

const done = {
  id: "done",
  key: "done",
  name: "Done",
  kind: "Done",
  color: "green",
  default: true,
  tickets: 3,
} as const satisfies Step;
const start = {
  id: "draft",
  key: "draft",
  name: "Drafting",
  kind: "In progress",
  color: "teal",
  default: true,
  tickets: 1,
} as const satisfies Step;
const review = {
  ...start,
  id: "review",
  key: "review",
  name: "Review",
  kind: "In review",
  color: "purple",
  tickets: 2,
} as const satisfies Step;
const steps: Step[] = [
  {
    ...start,
    outcomes: [
      {
        id: "submitted",
        name: "Submitted",
        to: { kind: "step", id: review.id },
      },
    ],
  },
  {
    ...review,
    outcomes: [
      { id: "accepted", name: "Accepted", to: { kind: "step", id: done.id } },
      {
        id: "changes",
        name: "Changes requested",
        to: { kind: "step", id: start.id },
      },
    ],
  },
  done,
];
const routes: WorkflowRoutes = {
  draft: [
    {
      outcome: "submitted",
      name: "Submitted",
      to: review,
      way: "on",
      instead: false,
    },
  ],
  review: [
    {
      outcome: "accepted",
      name: "Accepted",
      to: done,
      way: "end",
      instead: false,
    },
    {
      outcome: "changes",
      name: "Changes requested",
      to: start,
      way: "back",
      instead: false,
    },
  ],
};
const meta = {
  title: "Workflow/Graph",
  component: WorkflowGraph,
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component:
          "Use the graph to see a Workflow’s steps in order and where each named outcome leads. In this example, Accepted leads to Done and Changes requested returns to Drafting.",
      },
    },
  },
  args: {
    name: "Editorial review",
    steps,
    layout: workflowGraphLayout(steps, routes),
    paneWidth: 700,
    paneHeight: 520,
    busy: false,
    card: (step) => (
      <button className="wf-card" type="button">
        {step.name}
      </button>
    ),
    onInsert: () => {},
    onMove: () => {},
    onOutcome: () => {},
  },
} satisfies Meta<typeof WorkflowGraph>;
export default meta;
type Story = StoryObj<typeof meta>;

export const ReturningOutcome: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-workflow-graph",
    "intent-review-outcome",
  ],
  render: (args) => (
    <div className="flex h-130 w-full">
      <WorkflowGraph {...args} />
    </div>
  ),
};
