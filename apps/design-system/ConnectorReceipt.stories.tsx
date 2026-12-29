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
          "The receipt beneath a Chat reply shows the saved outcome of each change. Confirmed changes can link to the service. Known actions use the saved tool identity. The original action and its approval remain in the Step.",
      },
    },
  },
} satisfies Meta<typeof ConnectorReceipt>;

export default meta;

export const ChangesOutsideTicketd: StoryObj<typeof meta> = {
  args: {
    id: "receipt",
    rows: [
      {
        id: "notion-page",
        tool: "notion-create-pages",
        change: {
          connector: "notion",
          target: "Checkout: retry fix",
          outcome: "made",
          link: "https://www.notion.so/checkout-retry-fix",
          why: null,
        },
      },
      {
        id: "linear-comment",
        tool: "create_comment",
        change: {
          connector: "linear",
          target: "Comment on MOR-128",
          outcome: "declined",
          link: null,
          why: null,
        },
      },
      {
        id: "notion-edit",
        tool: "notion-update-page",
        change: {
          connector: "notion",
          target: "Suggest an edit to “Checkout brief”",
          outcome: "blocked",
          link: null,
          why: "Blocked in Settings",
        },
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
    await expect(canvas.getByText("New page in Notion")).toBeVisible();
    await expect(canvas.getByText("Blocked in Settings")).toBeVisible();
    await expect(canvas.queryByText("Blocked")).not.toBeInTheDocument();
    await expect(canvas.getAllByRole("link")).toHaveLength(1);
  },
};
