import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState, type ComponentProps } from "react";
import { ChoiceList } from "./choice-list";

function Sections({
  size = "default",
}: Pick<ComponentProps<typeof ChoiceList>, "size">) {
  const [selected, setSelected] = useState(["summary"]);
  return (
    <section className="w-72 max-w-full">
      <ChoiceList
        label="Report sections"
        selected={selected}
        size={size}
        groups={[
          { value: "summary", label: "Summary" },
          { value: "notes", label: "Notes" },
          {
            value: "cost",
            label: "Cost",
            disabled: true,
            reason: "Requires billing access",
          },
        ]}
        autoFocus={false}
        searchPlaceholder="Search sections"
        onSelect={(value) =>
          setSelected((current) =>
            current.includes(value)
              ? current.filter((item) => item !== value)
              : [...current, value],
          )
        }
      />
      <p role="status" className="mt-2 text-sm text-muted-foreground">
        {selected.length} selected
      </p>
    </section>
  );
}

const meta = {
  title: "Components/Choice list",
  component: Sections,
  subcomponents: { ChoiceList },
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component:
          "Use a searchable ChoiceList in a popover or dialog for a longer set. Type to filter, use arrows to highlight a row and Enter to toggle it. Keep the list open for multiple choices and explain unavailable rows. Use Picker for a single short list. [ChoiceList source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/choice-list.tsx) · [Bulk tag dialog](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/tickets/BulkTagDialog.tsx)",
      },
    },
  },
  args: { size: "default" },
  argTypes: { size: { control: "radio", options: ["default", "tall"] } },
} satisfies Meta<typeof Sections>;
export default meta;
export const Multiple: StoryObj<typeof meta> = {
  tags: [
    "canonical",
    "manifest",
    "intent-choice-list",
    "intent-multi-select",
    "intent-search-options",
  ],
};
