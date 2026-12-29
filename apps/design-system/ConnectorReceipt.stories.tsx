import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect } from "storybook/test";
import { ConnectorReceipt } from "@/features/chats/ConnectorReceipt";
import "@/features/chats/chats.css";
import "@/features/chats/rich-blocks.css";

const meta = {
  title: "Product Examples/Connector receipts",
  component: ConnectorReceipt,
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component:
          "The receipt beneath a Chat reply shows the saved outcome of each change. Confirmed changes can link to the service. The original action and its approval remain in the Step.",
      },
    },
  },
} satisfies Meta<typeof ConnectorReceipt>;

export default meta;

export const ChangesOutsideTicketd: StoryObj<typeof meta> = {
  args: {
    changes: [
      {
        connector: "linear",
        target: "Checkout retry fix",
        outcome: "made",
        link: "https://linear.example.test/workspace/issue/TEST-12",
        why: null,
      },
      {
        connector: "linear",
        target: "Comment on TEST-7",
        outcome: "declined",
        link: null,
        why: null,
      },
      {
        connector: "linear",
        target: "Edit TEST-8",
        outcome: "blocked",
        link: null,
        why: null,
      },
      {
        connector: "linear",
        target: "Refund issue",
        outcome: "not_confirmed",
        link: null,
        why: "Linear stopped answering. Check the issue before trying again.",
      },
    ],
  },
  tags: [
    "canonical",
    "manifest",
    "intent-connector-receipt",
    "intent-external-changes",
  ],
  play: async ({ canvas }) => {
    const receipt = canvas.getByRole("region", { name: "Outside ticketd" });
    await expect(receipt).toBeVisible();
    await expect(canvas.getByText("Not confirmed")).toBeVisible();
    await expect(canvas.getAllByRole("link")).toHaveLength(1);
  },
};
