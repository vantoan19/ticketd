import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { DesktopIcon } from "./desktop-icon";
import { emptyCopy } from "@/lib/empty-copy-views";
import { EmptyState } from "./empty-state";
import { IconTile } from "./icon-tile";
import { Badge, FilterChip } from "./badge";
import { Button } from "./button";
import { StatusLabel } from "./status-label";

function FilteredTickets({
  inline,
  project,
}: {
  inline: boolean;
  project: string;
}) {
  const [filtered, setFiltered] = useState(true);
  const copy = emptyCopy("tickets-filters", { name: project, filters: 1 });
  return (
    <div className="grid w-md max-w-full justify-items-start gap-3">
      {filtered ? (
        <>
          <FilterChip
            dimension="Status"
            value="Blocked"
            removeLabel="Remove Status is Blocked"
            onRemove={() => setFiltered(false)}
          />
          <EmptyState
            role="status"
            size={inline ? "inline" : "block"}
            icon={<DesktopIcon name="SearchX" size={inline ? 16 : 20} />}
            title={copy.title}
            description={copy.sentence}
            action={
              <Button
                size="sm"
                variant="outline"
                onClick={() => setFiltered(false)}
              >
                Clear filters
              </Button>
            }
          />
        </>
      ) : (
        <>
          <div
            role="status"
            className="flex flex-wrap items-center gap-2 text-sm"
          >
            Weekly review{" "}
            <Badge variant="ticket-tag" size="sm">
              Docs
            </Badge>
            <StatusLabel tone="ready" size="caption">
              Ready
            </StatusLabel>
          </div>
          <Button size="sm" variant="outline" onClick={() => setFiltered(true)}>
            Filter by Blocked
          </Button>
        </>
      )}
    </div>
  );
}

const meta = {
  title: "Components/Empty state",
  component: FilteredTickets,
  subcomponents: { EmptyState, IconTile, Badge, FilterChip },
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component:
          "Required — distinguish an empty result from a failed read. Default — show one way back. Tab to the chip and press Enter to clear the filter. Use a block with an IconTile for the whole list, an inline message in a section and a hint for missing selection. Badges name records and tags. [Source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/empty-state.tsx) · [Related example](./?path=/story/components-failures-and-alerts--load-failure)",
      },
    },
  },
  args: { inline: false, project: "Release notes" },
} satisfies Meta<typeof FilteredTickets>;
export default meta;
type Story = StoryObj<typeof meta>;
export const NoMatches: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-empty-state",
    "intent-no-results",
    "intent-filter-chip",
    "intent-badge",
    "intent-icon-tile",
  ],
};
export const Inline: Story = { args: { inline: true } };
export const NoSelection: Story = {
  render: () => (
    <EmptyState size="hint" title={emptyCopy("attachments-select").title} />
  ),
};
export const Labels: Story = {
  render: () => (
    <div className="flex flex-wrap items-center gap-2">
      <Badge>Draft</Badge>
      <Badge variant="ticket-tag">Design</Badge>
      <Badge variant="source">#98</Badge>
      <Badge variant="filled">Spec</Badge>
      <Badge variant="experimental">Experimental</Badge>
      <Badge variant="linked">Linked</Badge>
      <Badge variant="doc">Release notes</Badge>
    </div>
  ),
};
