import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { Button } from "./button";

const meta = {
  title: "Components/Button",
  component: Button,
  parameters: {
    docs: {
      description: {
        component: [
          "Use one filled primary action per group. In a dialog, keep Cancel next to the commit action. Keep the label in place while pending and use the busy state to preserve focus and suppress repeat activation. Pair a bound shortcut with aria-keyshortcuts.",
          "[Button source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/button.tsx) · [Interaction guidance](https://github.com/vantoan19/ticketd/blob/main/docs/design/components.md#control-and-state-recipes)",
        ].join("\n\n"),
      },
    },
    controls: { include: ["children", "variant", "size", "busy", "disabled"] },
  },
  args: {
    children: "Save changes",
    variant: "default",
    size: "default",
    disabled: false,
    busy: false,
    onClick: fn(),
  },
  argTypes: {
    disabled: { control: "inline-radio", options: [false, true] },
    busy: { control: "inline-radio", options: [false, true] },
    children: { name: "Label", control: "text" },
    variant: {
      control: "select",
      options: [
        "default",
        "secondary",
        "outline",
        "paper",
        "property",
        "ghost",
        "ghost-foreground",
        "ghost-destructive",
        "attention",
        "card",
        "destructive",
        "link",
      ],
    },
    size: {
      control: "select",
      options: [
        "default",
        "xs",
        "compact",
        "compact-caption",
        "field-action",
        "field-picker",
        "compact-wrap",
        "compact-responsive",
        "quiet",
        "heading-disclosure",
        "quiet-disclosure",
        "inline",
        "card",
        "popover-row",
        "sm",
        "lg",
      ],
    },
  },
} satisfies Meta<typeof Button>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Save changes or submit a form with the single primary action on this surface. */
export const Primary: Story = {
  args: { size: "sm" },
  tags: [
    "canonical",
    "manifest",
    "intent-save-changes",
    "intent-submit-form",
    "intent-primary-action",
  ],
};

export const Secondary: Story = {
  args: { variant: "secondary", children: "Save draft" },
};

export const Destructive: Story = {
  args: { variant: "destructive", children: "Delete draft" },
};

export const Disabled: Story = {
  args: { disabled: true },
  parameters: {
    docs: {
      description: { story: "Disable Save changes until the draft has edits." },
    },
  },
};

export const Busy: Story = {
  args: { busy: true, size: "sm" },
  parameters: {
    docs: {
      description: {
        story: "While saving, retain focus and prevent duplicate submissions.",
      },
    },
  },
};
