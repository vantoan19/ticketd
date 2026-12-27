import type { Meta, StoryObj } from "@storybook/react-vite";
import { ReportPreferences } from "./ReportPreferences";

const meta = {
  title: "Interaction Patterns/Record settings",
  component: ReportPreferences,
  tags: ["autodocs"],
  parameters: {
    layout: "padded",
    docs: {
      description: {
        component:
          "Use Field and an inline Input for a single setting with a short draft. Validate at the field and keep the draft visible during saving or when the saved value changes. Enter submits once. Escape discards an unsaved draft and returns focus to Edit. Use [a dialog](./?path=/story/scenario-patterns-records--edit) for edits that need more context. [Field states](./?path=/story/components-fields-and-validation--validation) · [Source](https://github.com/vantoan19/ticketd/blob/main/apps/design-system/ReportPreferences.tsx)",
      },
    },
  },
  args: { conflict: false },
} satisfies Meta<typeof ReportPreferences>;
export default meta;
type Story = StoryObj<typeof meta>;
export const Inline: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-inline-editing",
    "intent-draft-management",
    "intent-pending-save",
    "intent-validation",
  ],
};
export const Conflict: Story = {
  args: { conflict: true },
  tags: [
    "canonical",
    "manifest",
    "intent-save-conflict",
    "intent-conflict-handling",
    "intent-resolve-conflict",
  ],
};
