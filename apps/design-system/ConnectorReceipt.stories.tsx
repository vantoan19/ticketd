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
          "The receipt beneath a Chat reply shows the saved outcome of each change. A confirmed change shows the item and where it is. The original action and its approval remain in the Step.",
      },
    },
  },
} satisfies Meta<typeof ConnectorReceipt>;

export default meta;

const words = (target: string, service: string) =>
  [target, "in", service].map((text) => ({ text }));

export const ChangesOutsideTicketd: StoryObj<typeof meta> = {
  args: {
    id: "receipt",
    rows: [
      {
        id: "notion-page",
        call: {
          verb: "create",
          words: words("“Checkout: retry fix”", "Notion"),
          connector: "notion",
          connector_tool: "notion-create-pages",
        },
        receipt: {
          summary: {
            connector: "notion",
            target: "“Checkout: retry fix”",
            outcome: "made",
            link: "https://www.notion.so/checkout-retry-fix",
            why: null,
          },
          approved_input: {
            place: "Private in Notion",
            before: null,
            exact:
              '{"creation_mode":"draft","pages":[{"properties":{"title":"Checkout: retry fix"},"content":"Support notes"}]}',
            preview: {
              kind: "page",
              title: "Checkout: retry fix",
              markdown: "Support notes",
            },
          },
          allowed_at: "2026-12-26T10:12:00Z",
        },
      },
      {
        id: "linear-comment",
        call: {
          verb: "comment",
          words: [{ text: "on" }, ...words("MOR-128", "Linear")],
          connector: "linear",
          connector_tool: "create_comment",
        },
        receipt: {
          summary: {
            connector: "linear",
            target: "MOR-128",
            outcome: "declined",
            link: null,
            why: null,
          },
          approved_input: null,
          allowed_at: null,
        },
      },
      {
        id: "notion-edit",
        call: {
          verb: "change",
          words: words("“Checkout brief”", "Notion"),
          connector: "notion",
          connector_tool: "notion-update-page",
        },
        receipt: {
          summary: {
            connector: "notion",
            target: "“Checkout brief”",
            outcome: "blocked",
            link: null,
            why: "This tool is blocked in Settings → Plugins.",
          },
          approved_input: null,
          allowed_at: null,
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
    await expect(canvas.getByText("Comment on MOR-128")).toBeVisible();
    await expect(
      canvas.getByRole("link", { name: "Open Checkout: retry fix in Notion" }),
    ).toBeVisible();
    await expect(canvas.getByText("Blocked in Settings")).toBeVisible();
    await expect(canvas.queryByText("Blocked")).not.toBeInTheDocument();
    await expect(canvas.getAllByRole("link")).toHaveLength(1);
  },
};
