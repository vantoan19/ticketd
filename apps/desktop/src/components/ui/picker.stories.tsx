import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { ChoiceTile, ChoiceTiles } from "./choice-tiles";
import { FieldGroup, FieldLabel } from "./field";
import { Picker } from "./picker";
import { SegmentedControl } from "./segmented-control";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "./select";
import { Switch } from "./switch";

function ReportPreferences({
  disabled,
  stacked,
  tiles,
  filter,
}: {
  disabled: boolean;
  stacked: boolean;
  /** Fit the options to their labels, with the active filter emphasized. */
  filter: boolean;
  tiles: "default" | "preview" | "rows";
}) {
  const [grouping, setGrouping] = useState("status");
  const [layout, setLayout] = useState("list");
  const [density, setDensity] = useState("compact");
  return (
    <div className="w-96 max-w-full">
      <FieldGroup>
        <Picker
          label="Group by"
          stacked={stacked}
          disabled={disabled}
          value={grouping}
          onValueChange={setGrouping}
          options={[
            { value: "status", label: "Status" },
            { value: "project", label: "Project" },
            { value: "none", label: "No grouping", clear: true },
          ]}
        />
        <ChoiceTiles
          aria-label="Report layout"
          variant={tiles}
          disabled={disabled}
          value={layout}
          onValueChange={setLayout}
        >
          <ChoiceTile
            value="list"
            title="List"
            description="Read one row at a time."
            aria-label="List"
          />
          <ChoiceTile
            value="board"
            title="Board"
            description="Compare columns."
            aria-label="Board"
          />
        </ChoiceTiles>
        <FieldLabel>
          <Switch disabled={disabled} />
          Include dates
        </FieldLabel>
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span>Density</span>
          <SegmentedControl
            aria-label="Density"
            {...(filter && { variant: "filter" })}
            value={density}
            onValueChange={setDensity}
            options={[
              { value: "compact", label: "Compact", disabled },
              { value: "detailed", label: "Detailed", disabled },
            ]}
          />
        </div>
      </FieldGroup>
    </div>
  );
}

const meta = {
  title: "Components/Selection",
  component: ReportPreferences,
  subcomponents: {
    Picker,
    Select,
    ChoiceTiles,
    ChoiceTile,
    Switch,
    SegmentedControl,
  },
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component:
          "Use Picker for one value, ChoiceTiles for options that need explanation and SegmentedControl for quick comparisons. A Switch controls an independent setting. Avoid a set of switches for mutually exclusive options. Tab enters each group. Use arrows to change a radio selection, Space to toggle a switch and Enter to confirm a picker option. Escape dismisses the list. [Picker source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/picker.tsx) · [Edit a report](./?path=/story/interaction-patterns-edit--recover)",
      },
    },
  },
  args: { disabled: false, stacked: true, tiles: "rows", filter: false },
  argTypes: {
    tiles: { control: "radio", options: ["default", "preview", "rows"] },
  },
} satisfies Meta<typeof ReportPreferences>;
export default meta;
type Story = StoryObj<typeof meta>;
export const Preferences: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-picker",
    "intent-choice-tiles",
    "intent-segmented-control",
    "intent-switch",
    "intent-single-choice",
  ],
};
export const Locked: Story = {
  args: { disabled: true, tiles: "rows", stacked: false },
};
/** Use Select directly for a compact trigger with custom items. Keep the current value visible and name the setting. */
export const CustomSelect: Story = {
  tags: ["canonical", "manifest", "intent-select"],
  parameters: { controls: { include: ["disabled"] } },
  render: ({ disabled }) => (
    <div className="flex w-72 max-w-full items-center justify-between gap-3 text-sm">
      <span>Frequency</span>
      <Select defaultValue="weekly" disabled={disabled}>
        <SelectTrigger aria-label="Frequency" size="compact" variant="ghost">
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          <SelectItem value="weekly">Weekly</SelectItem>
          <SelectItem value="monthly">Monthly</SelectItem>
        </SelectContent>
      </Select>
    </div>
  ),
};
