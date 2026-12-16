import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState, type ComponentProps } from "react";
import { ChevronDown } from "lucide-react";
import { Button } from "./button";
import { Popover, PopoverContent, PopoverTrigger } from "./popover";
import { ChoiceList } from "./choice-list";

function Sections({
  size = "default",
}: Pick<ComponentProps<typeof ChoiceList>, "size">) {
  const [selected, setSelected] = useState(["summary"]);
  return (
    <Popover>
      <PopoverTrigger asChild>
        <Button variant="outline">
          Report sections
          <span className="text-muted-foreground">
            {selected.length} selected
          </span>
          <ChevronDown aria-hidden />
        </Button>
      </PopoverTrigger>
      <PopoverContent
        align="start"
        variant="list"
        aria-label="Choose report sections"
      >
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
          searchPlaceholder="Search sections"
          onSelect={(value) =>
            setSelected((current) =>
              current.includes(value)
                ? current.filter((item) => item !== value)
                : [...current, value],
            )
          }
        />
      </PopoverContent>
    </Popover>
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
          "Use a searchable ChoiceList in a popover or dialog for a longer set. Open Report sections, type to filter, use arrows to highlight a row and Enter to toggle it. Escape returns to the trigger with the new count. Keep the list open for multiple choices and explain unavailable rows. Use Picker for a single short list. [ChoiceList source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/choice-list.tsx) · [Bulk tag dialog](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/tickets/BulkTagDialog.tsx)",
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
