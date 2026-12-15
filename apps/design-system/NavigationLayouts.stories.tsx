import type { Meta, StoryObj } from "@storybook/react-vite";
import { Navigation } from "./Navigation";

const meta = {
  title: "Layout Patterns/Navigation",
  component: Navigation,
  tags: ["autodocs"],
  args: { stacked: false, view: "shell" },
  parameters: {
    layout: "fullscreen",
    controls: { include: ["stacked"] },
    docs: {
      story: { inline: false, height: "560px" },
      description: {
        component: [
          "**Required** — Give each pane one header and its own scroll region. Keep the way back visible. In the application shell, change destinations without discarding each destination’s list state.",
          "**Default** — Start with the 232px sidebar and one inset content panel. Below 768px, open navigation from the header. At 880px of content width, a 360px navigator and resizable divider leave at least 480px for detail. Drag the divider or use arrow keys on it.",
          "**Flexible** — Stack the detail to give a record the whole surface. In that view a 232px supporting rail folds into the reading column when the detail shrinks below 760px. The same context remains available.",
          "[Responsive rules](https://github.com/vantoan19/ticketd/blob/main/docs/design/layout-and-motion.md#shell-splits-and-responsive-rules) · [Workspace source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/tickets/TicketWorkspaceView.tsx) · [Try search and selection](./?path=/story/interaction-patterns-navigation--browse)",
        ].join("\n\n"),
      },
    },
  },
} satisfies Meta<typeof Navigation>;
export default meta;
type Story = StoryObj<typeof meta>;
/** Search All tickets, switch to In progress and return. Activate All tickets again to reset the place. */
export const ApplicationShell: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-application-shell",
    "intent-destination-navigation",
  ],
};
/** Keep the list visible while reviewing related tickets. Select stacked or narrow the preview to follow the single-pane return path. */
export const ListAndDetail: Story = {
  args: { view: "detail" },
  tags: [
    "canonical",
    "manifest",
    "intent-list-and-detail",
    "intent-split-panes",
  ],
};
/** Keep metadata near the record when the reading task needs the full surface. */
export const SupportingPane: Story = {
  args: { view: "support", stacked: true },
  tags: [
    "canonical",
    "manifest",
    "intent-supporting-pane",
    "intent-context-rail",
  ],
};
