import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { TagPicker } from "./tag-picker";

function TicketTags({
  size,
  disabled,
  longList,
}: {
  size: "sm" | "field";
  disabled: boolean;
  longList: boolean;
}) {
  const [values, setValues] = useState<string[]>([]);
  return (
    <TagPicker
      label="Tags"
      size={size}
      disabled={disabled}
      suggestions={
        longList
          ? [
              "docs",
              "release",
              "design",
              ...Array.from(
                { length: 30 },
                (_, index) => `Release candidate ${index + 1}`,
              ),
            ]
          : ["docs", "release", "design"]
      }
      values={values}
      onChange={setValues}
    />
  );
}

const meta = {
  title: "Product Components/Tag picker",
  component: TicketTags,
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component:
          "Use TagPicker when people can choose several tags and create a new one. For a fixed vocabulary, use ChoiceList. Type **DOCS** and press Enter to reuse docs. Type a new name to create a tag. Enable longList to try scrolling choices with search still in view. Selecting an existing suggestion keeps its place in the list. Escape closes the list and returns focus to the trigger. Use field in a dialog and sm in a toolbar. [Source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/tag-picker.tsx)",
      },
    },
  },
  args: { size: "field", disabled: false, longList: false },
  argTypes: { size: { control: "radio", options: ["field", "sm"] } },
} satisfies Meta<typeof TicketTags>;
export default meta;
export const Tags: StoryObj<typeof meta> = {
  tags: ["canonical", "manifest", "intent-tag-picker", "intent-add-tags"],
};
