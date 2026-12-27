import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState, type ComponentProps } from "react";
import { fn } from "storybook/test";
import { SearchInput } from "./search-input";

const reports = ["Weekly review", "Release notes", "Monthly summary"];

function ReportSearch({
  onValueChange,
  ...args
}: ComponentProps<typeof SearchInput>) {
  const [query, setQuery] = useState(args.value);
  const matches = reports.filter((name) =>
    name.toLowerCase().includes(query.trim().toLowerCase()),
  );
  return (
    <section className="flex w-80 max-w-full flex-col gap-3">
      <SearchInput
        {...args}
        aria-label="Search reports"
        placeholder="Search reports…"
        value={query}
        onValueChange={(value) => {
          setQuery(value);
          onValueChange(value);
        }}
        count={matches.length}
      />
      <ul aria-label="Reports" className="grid gap-2">
        {matches.map((name) => (
          <li key={name}>{name}</li>
        ))}
      </ul>
      {!matches.length && <p role="status">No matches</p>}
    </section>
  );
}

const meta = {
  title: "Components/Search input",
  component: SearchInput,
  tags: ["autodocs"],
  parameters: {
    controls: { include: ["size", "fill", "clearable", "disabled"] },
    docs: {
      description: {
        component:
          "Use SearchInput to filter a collection. The count precedes the clear button. Press Escape to clear the query without leaving the field. Use the small size in a toolbar and default in a dialog. Avoid resizing the input as results change. For choosing a value, use ChoiceList instead. [SearchInput source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/search-input.tsx)",
      },
    },
  },
  args: {
    value: "",
    onValueChange: fn(),
    size: "sm",
    fill: true,
    clearable: true,
    disabled: false,
  },
  argTypes: { size: { options: ["sm", "default"], control: "radio" } },
  render: (args) => <ReportSearch {...args} />,
} satisfies Meta<typeof SearchInput>;

export default meta;
type Story = StoryObj<typeof meta>;
export const Filter: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-filter-results",
    "intent-search-input",
    "intent-clear-search",
  ],
};
export const NoMatches: Story = { args: { value: "Archive", size: "default" } };
