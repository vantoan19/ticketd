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
          "Use inline editing for a single setting with a short draft. Required — validate at the field, retain the draft during a save and require a choice if the saved value changed. Default — Enter submits once, Escape discards an unsaved draft and focus returns to Edit. Flexible — an independent switch changes immediately. Use [a dialog](./?path=/story/scenario-patterns-records--edit) when the task needs more context. [Source](https://github.com/vantoan19/ticketd/blob/main/apps/design-system/ReportPreferences.tsx)",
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
