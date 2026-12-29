import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect } from "storybook/test";
import { InboxChat } from "./InboxChat";
const meta = {
  title: "Product Examples/Chats",
  component: InboxChat,
  args: { start: "chat", example: "question", answerMode: "immediate" },
  argTypes: {
    start: { control: false },
    answerMode: {
      control: "select",
      options: ["immediate", "pending", "fail once"],
    },
    example: {
      control: "select",
      options: [
        "question",
        "multiple questions",
        "choose several",
        "split approval",
        "described approval",
      ],
    },
  },
  tags: ["autodocs"],
  parameters: {
    layout: "padded",
    docs: {
      description: {
        component: [
          "Inspect a Chat opened from Inbox. The request title receives focus and the status reads Question. Use the arrow keys and Enter, or press the numbered shortcut from the request. Escape moves to Back to Inbox.",
          "After you choose an audience, the reply stays in the local example and the status changes to Working. The Inbox keeps only outstanding requests. Open the other Chat to try the same path from its row.",
          "Choose Multiple questions to answer in order, then use Back to edit an earlier answer. Use the Choose several example to toggle options and write a custom answer. The count includes the custom answer when the field contains text.",
          "Choose Split approval to see the one-time grant, the arrow for wider grants and the Deny button. Focus the request and press 2 to allow the session, or open the arrow and review the exact grant label first. Escape closes the menu and returns focus to the arrow.",
          "Choose Described approval for numbered rows that keep the grant scope visible beside the exact command and Copy action. Pick Pending or Fail once to inspect sending and retry states.",
          "This focused example uses the desktop request dock, WaitingCard header, Button, ButtonKeyHint and Textarea for questions, and DropdownMenu, IconButton and Tooltip for approvals. It sends no message to a provider.",
          "[Request dock source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/chats/ActivityDock.tsx) · [Start from Inbox](./?path=/story/product-examples-inbox--needs-you)",
        ].join("\n\n"),
      },
    },
  },
} satisfies Meta<typeof InboxChat>;
export default meta;
export const WaitingForInput: StoryObj<typeof meta> = {
  render: (args) => (
    <InboxChat
      key={JSON.stringify([args.example, args.answerMode])}
      {...args}
    />
  ),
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
    "intent-approval",
    "intent-wider-grant",
  ],
};
