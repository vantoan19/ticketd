import type { Meta, StoryObj } from "@storybook/react-vite";
import { ReportManager } from "./ReportManager";

const meta = {
  title: "Scenario Patterns/Records",
  component: ReportManager,
  tags: ["autodocs"],
  parameters: {
    layout: "padded",
    docs: {
      description: {
        component:
          "Use the sample report list to create, edit and delete records. Required — validate before committing, name what deletion removes, start destructive confirmation on Cancel and preserve the record on failure. Escape retains each create or edit draft and returns to the opener. Cancel discards that draft. After deletion focus moves to New report. Default — use one dialog, with Retry in place. Flexible — use [inline editing](./?path=/story/interaction-patterns-record-settings--inline) for a single familiar setting. [Dialog guidance](https://github.com/vantoan19/ticketd/blob/main/docs/design/components.md) · [Source](https://github.com/vantoan19/ticketd/blob/main/apps/design-system/ReportManager.tsx)",
      },
    },
  },
  args: { start: "create", failDelete: false },
  argTypes: { start: { control: false } },
} satisfies Meta<typeof ReportManager>;
export default meta;
type Story = StoryObj<typeof meta>;

export const Create: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-create-record",
    "intent-new-record",
    "intent-form-validation",
    "intent-dialog-editing",
  ],
};
export const Edit: Story = {
  args: { start: "edit" },
  tags: [
    "canonical",
    "manifest",
    "intent-edit-record",
    "intent-open-and-dismiss-overlays",
    "intent-dialog-focus-return",
  ],
};
export const Delete: Story = {
  args: { start: "delete", failDelete: true },
  tags: [
    "canonical",
    "manifest",
    "intent-delete-record",
    "intent-destructive-actions",
    "intent-confirm-delete",
    "intent-retry-delete",
  ],
};
