import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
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
  const [chosen, setChosen] = useState<PickRecord[]>([]);
  return (
    <div className="w-96 max-w-full">
      <RecordPicker
        things="records"
        rows={rows}
        search={search}
        exclude={chosen.map((record) => record.key)}
        onPick={(record) => setChosen([...chosen, record])}
      />
      <output className="text-sm text-muted-foreground">
        {chosen.length
          ? "Selected " + chosen.map((record) => record.title).join(", ")
          : "Select records to link"}
      </output>
    </div>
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
          "Use RecordPicker for mixed records or documents. Supply recent groups, unique keys and a search function. Exclude selected keys to prevent duplicate links. Type **release**, move with the arrow keys and press Enter. Use TicketPicker for ticket-only searches that need exact reference lookup. [Source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/tickets/RecordPicker.tsx)",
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
