import type { Meta, StoryObj } from "@storybook/react-vite";
import { ReleaseBoard as Board } from "./ReleaseBoard";
import { Connections as Canvas } from "./ReleaseCanvas";
import { Reader } from "./ReleaseReader";

const meta = {
  title: "Interaction Patterns/Read and rearrange",
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component: [
          "Required — preserve visible content, focus and selection through background refresh. Let the person reverse or stop a move immediately. Keyboard users must be able to reach the same outcome as pointer users.",
          "Default — use a skeleton for the initial load, a clear way back for empty results and Retry for temporary failures. Variation — pause a request in these examples to inspect it before choosing Finish loading or Finish refresh.",
          "Try the examples with reduced motion. The same actions should settle immediately. [Motion and layout guidance](https://github.com/vantoan19/ticketd/blob/main/docs/design/layout-and-motion.md)",
        ].join("\n\n"),
      },
    },
  },
} satisfies Meta;
export default meta;
type Story = StoryObj<typeof meta>;
export const RefreshWhileReading: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-loading",
    "intent-background-refresh",
    "intent-retain-scroll",
  ],
  parameters: {
    docs: {
      description: {
        story:
          "Finish loading. Scroll to the handoff, start a refresh and keep reading. The document should stay at the same point when you finish the refresh.",
      },
    },
  },
  render: () => <Reader initial="loading" />,
};
export const CancelReorder: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-dragging",
    "intent-reordering",
    "intent-motion-interruption",
    "intent-cancel-drag",
  ],
  parameters: {
    docs: {
      description: {
        story:
          "While the board refreshes, pick up Review notes with Space. Press Down then Up quickly, move right across a lane and press Escape. Both the original position and keyboard focus return. Drag and release to commit a move instead.",
      },
    },
  },
  render: () => <Board initial="refreshing" />,
};
export const ResizeAndPan: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-resizing",
    "intent-interrupt-transition",
    "intent-empty-results",
  ],
  parameters: {
    layout: "padded",
    docs: {
      description: {
        story:
          "Clear the filters. Resize the graph with the divider or the Up and Down keys. Choose Publish release and drag the background during the transition. Your pan takes priority and the same record stays selected.",
      },
    },
  },
  render: () => <Canvas initial="empty" />,
};
