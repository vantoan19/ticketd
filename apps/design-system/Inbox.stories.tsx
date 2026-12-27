import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect } from "storybook/test";
import { InboxChat } from "./InboxChat";
const meta = {
  title: "Product Examples/Inbox",
  component: InboxChat,
  args: { start: "inbox" },
  argTypes: { start: { control: false } },
  tags: ["autodocs"],
  parameters: {
    layout: "padded",
    docs: {
      description: {
        component: [
          "Use Inbox to find work that needs an answer. Status text explains why a Chat appears here. A question still needs attention after you mark the row read.",
          "Focus an entry and press Enter to inspect the question. Escape from the request moves focus to Back to Inbox. Activate it to return to the same entry. The Inbox stays mounted to retain its scroll position.",
          "Answering a question removes it from Needs you. Back now focuses the next waiting entry. Both conversations are local examples and never contact a provider.",
          "[Inbox source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/tickets/Inbox.tsx) · [Open the waiting Chat](./?path=/story/product-examples-chats--waiting-for-input)",
        ].join("\n\n"),
      },
    },
  },
} satisfies Meta<typeof InboxChat>;
export default meta;
export const NeedsYou: StoryObj<typeof meta> = {
  play: async ({ canvas }) => {
    const pane = canvas.getByRole("region", { name: "Inbox" });
    await expect(pane).toBeVisible();
    // jsdom has no layout. Measure the pane when the viewport has a width.
    if (pane.ownerDocument.documentElement.clientWidth > 0)
      await expect(pane.getBoundingClientRect().width).toBeGreaterThan(0);
  },
  tags: ["canonical", "manifest", "intent-inbox", "intent-open-chat"],
};
