import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect } from "storybook/test";
import { InboxChat } from "./InboxChat";
const meta = {
  title: "Product Examples/Chats",
  component: InboxChat,
  args: { start: "chat" },
  argTypes: { start: { control: false } },
  tags: ["autodocs"],
  parameters: {
    layout: "padded",
    docs: {
      description: {
        component: [
          "Inspect a Chat opened from Inbox. The request title receives focus and the status reads Question. Use the arrow keys and Enter, or press the numbered shortcut from the request. Escape moves to Back to Inbox.",
          "After you choose an audience, the reply stays in the local example and the status changes to Working. The Inbox keeps only outstanding requests. Open the other Chat to try the same path from its row.",
          "This focused example uses the desktop request dock and status indicator. It sends no message to a provider.",
          "[Request dock source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/chats/ActivityDock.tsx) · [Start from Inbox](./?path=/story/product-examples-inbox--needs-you)",
        ].join("\n\n"),
      },
    },
  },
} satisfies Meta<typeof InboxChat>;
export default meta;
export const WaitingForInput: StoryObj<typeof meta> = {
  play: async ({ canvas }) => {
    const pane = canvas.getByRole("region", { name: "Chat" });
    await expect(pane).toBeVisible();
    // jsdom has no layout. Measure the pane when the viewport has a width.
    if (pane.ownerDocument.documentElement.clientWidth > 0)
      await expect(pane.getBoundingClientRect().width).toBeGreaterThan(0);
  },
  tags: [
    "canonical",
    "manifest",
    "intent-chats",
    "intent-answer-chat",
    "intent-question",
  ],
};
