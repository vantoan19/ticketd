import type { Meta, StoryObj } from "@storybook/react-vite";
import { Reader } from "./ReleaseReader";
import { contentStates, readGuidance } from "./content-states";

const meta = {
  title: "Layout Patterns/Reading surface",
  component: Reader,
  tags: ["autodocs"],
  args: { initial: "ready" },
  argTypes: contentStates,
  parameters: {
    docs: {
      description: {
        component: [
          "Use for focused reading in Documents or a long record. Required — keep one header above one vertical scroll area. Default — center the prose at up to 640px. The gutters shrink on narrow screens. Variation — use a supporting rail only with enough width for both.",
          "Tab into the article and use Page Down. Refresh while reading to verify the scroll position stays put. Clearing filters or retrying returns focus to Refresh.",
          readGuidance,
          "[Layout guidance](https://github.com/vantoan19/ticketd/blob/main/docs/design/layout-and-motion.md) · [Markdown reader](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/markdown/MarkdownDocument.tsx)",
        ].join("\n\n"),
      },
    },
  },
} satisfies Meta<typeof Reader>;
export default meta;
type Story = StoryObj<typeof meta>;
export const Read: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-reading-surface",
    "intent-read-document",
    "intent-scroll",
  ],
};
export const Loading: Story = { args: { initial: "loading" } };
export const NoMatches: Story = { args: { initial: "empty" } };
export const Unavailable: Story = { args: { initial: "unavailable" } };
export const Refreshing: Story = { args: { initial: "refreshing" } };
