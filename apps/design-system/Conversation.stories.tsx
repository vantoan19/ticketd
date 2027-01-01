import type { Meta, StoryObj } from "@storybook/react-vite";
import { AgentWork } from "./AgentWork";

const meta = {
  title: "Layout Patterns/Conversation",
  component: AgentWork,
  tags: ["autodocs"],
  args: { start: "new", stacked: false },
  argTypes: { start: { control: false } },
  parameters: {
    layout: "fullscreen",
    docs: {
      story: { inline: false, height: "620px" },
      description: {
        component: [
          "**Required** — Keep the message draft, transcript and pending decision when the panel changes size. The transcript scrolls independently between a fixed header and the current action.",
          "**Default** — The conversation and dock share a 736px column with 32px gutters. Prose measures up to 684px. At pane widths of 580px or less, the gutters are 16px. The 272px list folds to a 48px rail below 1200px and stacks below 780px. Use Back to Chats to revisit the list, then press Enter to reopen the conversation.",
          "**Results** — Show a Turn’s results in one Paper & Dot card. In a narrow column, put ticket and commit metadata on a second line so the titles retain the full row width.",
          "**Returning to a Chat** — Place the unread divider at the saved reading position, including inside a running Turn. Keep its arrival counts fixed during the visit.",
          "**Flexible** — Force the stacked view with the control. Expand the list to read the full title while there is room.",
          "[Native Chat layout](https://github.com/vantoan19/ticketd/blob/main/docs/design/layout-and-motion.md#native-chat-and-first-run) · [Try agent review](./?path=/story/scenario-patterns-human-and-ai-agent-work--review)",
        ].join("\n\n"),
      },
    },
  },
} satisfies Meta<typeof AgentWork>;
export default meta;
type Story = StoryObj<typeof meta>;
export const Conversation: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-conversation-layout",
    "intent-chat-layout",
  ],
};
export const Stacked: Story = {
  args: { stacked: true },
  tags: [
    "canonical",
    "manifest",
    "intent-stacked-chat",
    "intent-return-to-chats",
  ],
};
