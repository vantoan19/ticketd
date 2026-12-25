import type { Meta, StoryObj } from "@storybook/react-vite";
import { Connections } from "./ReleaseCanvas";
import { contentStates, readGuidance } from "./content-states";

const meta = {
  title: "Layout Patterns/Canvas",
  component: Connections,
  tags: ["autodocs"],
  args: { initial: "ready" },
  argTypes: contentStates,
  parameters: {
    layout: "padded",
    docs: {
      description: {
        component: [
          "Use a canvas for connections that are hard to follow in a list. The graph owns pan and zoom, the list owns its scroll and either can change the same selection. Keep a keyboard route to every node and name the relationship or branch in text.",
          "Default — use the top two thirds for the graph and a resizable list below. This keeps the graph wide even in narrow panes. Variation — use a side inspector when width permits.",
          "Drag the divider or focus it and press Up or Down. Select Verify build to center the graph. Pan while the view is gliding to take over immediately. Fit to view restores context. Verify that hovering a neighbor leaves Verify build visibly selected and that keyboard focus stays visible on both. Selection survives resizing and refresh.",
          readGuidance,
          "[Connections canvas](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/documents/ContextGraphCanvas.tsx) · [Graph motion](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/graph-zoom.ts)",
        ].join("\n\n"),
      },
    },
  },
} satisfies Meta<typeof Connections>;
export default meta;
type Story = StoryObj<typeof meta>;
export const Inspect: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-canvas",
    "intent-graph",
    "intent-pan-and-zoom",
    "intent-resize-canvas",
  ],
};
export const Filtered: Story = { args: { initial: "empty" } };
