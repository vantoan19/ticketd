import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { Plus } from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { RecordPicker, type PickRecord } from "./RecordPicker";

const records: PickRecord[] = [
  {
    kind: "ticket",
    key: "ticket:T-DS12",
    title: "Review release checklist",
    reference: "T-DS12",
    status: "In progress",
  },
  {
    kind: "document",
    key: "document:notes",
    title: "Release notes",
    caption: "Draft",
  },
  { kind: "project", key: "project:mobile", title: "Mobile" },
  { kind: "plan", key: "plan:launch", title: "Launch" },
];

async function search(query: string) {
  const text = query.toLowerCase();
  if (!text) return { groups: [{ heading: "Recent", records }] };
  return {
    groups: [
      {
        records: records.filter(
          (record) =>
            record.title.toLowerCase().includes(text) ||
            (record.kind === "ticket" &&
              record.reference.toLowerCase().includes(text)),
        ),
      },
    ],
  };
}

function RelatedRecords({ rows }: { rows: number }) {
  const [open, setOpen] = useState(false);
  const [chosen, setChosen] = useState<PickRecord[]>([]);
  return (
    <section className="grid w-96 max-w-full gap-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="text-sm font-medium">Release planning</h3>
        <Popover open={open} onOpenChange={setOpen}>
          <PopoverTrigger asChild>
            <Button variant="outline" size="sm">
              <Plus aria-hidden /> Link a record
            </Button>
          </PopoverTrigger>
          <PopoverContent
            align="end"
            variant="list"
            className="min-w-80"
            aria-label="Link a record"
          >
            <RecordPicker
              things="records"
              rows={rows}
              search={search}
              exclude={chosen.map((record) => record.key)}
              onPick={(record) => {
                setChosen([...chosen, record]);
                setOpen(false);
              }}
            />
          </PopoverContent>
        </Popover>
      </div>
      <output className="text-sm text-muted-foreground">
        {chosen.length
          ? `Linked records (${chosen.length})`
          : "No linked records"}
      </output>
      {chosen.length > 0 && (
        <ul className="grid gap-2 text-sm">
          {chosen.map((record) => (
            <li key={record.key}>{record.title}</li>
          ))}
        </ul>
      )}
    </section>
  );
}

const meta = {
  title: "Product Components/Record picker",
  component: RelatedRecords,
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component:
          "Use RecordPicker for mixed records or documents. Supply recent groups, unique keys and a search function. Exclude selected keys to prevent duplicate links. Choose Link a record, type **release**, move with the arrow keys and press Enter. Picking a record links it immediately and closes the popover. Escape closes without linking. Use TicketPicker for ticket-only searches that need exact reference lookup. [Source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/tickets/RecordPicker.tsx)",
      },
    },
  },
  args: { rows: 5 },
  argTypes: { rows: { control: { type: "range", min: 2, max: 8 } } },
} satisfies Meta<typeof RelatedRecords>;
export default meta;
export const Recent: StoryObj<typeof meta> = {
  tags: [
    "canonical",
    "manifest",
    "intent-record-picker",
    "intent-link-records",
  ],
};
