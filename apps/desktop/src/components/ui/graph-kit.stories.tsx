import type { Meta, StoryObj } from "@storybook/react-vite";
import { useRef, useState } from "react";
import { DesktopIcon } from "./desktop-icon";
import {
  GraphCanvas,
  GraphLegend,
  GraphNodeCard,
  GraphPanel,
  GraphPanelHead,
  GraphPanelSection,
  GraphPanelActions,
  GraphRow,
  ZoomControls,
  AvailabilityMark,
  GraphFlowLane,
  GraphIsland,
} from "./graph-kit";

function Dependencies({
  title,
  view,
}: {
  title: string;
  view: "canvas" | "lane" | "island";
}) {
  const [first, setFirst] = useState(true);
  const [zoom, setZoom] = useState(1);
  const active = useRef<HTMLButtonElement>(null);
  const review = {
    reference: "T-DE1",
    title: "Check the weekly summary",
    meta: "Ready",
  };
  const publish = { reference: "T-DE2", title, meta: "Blocked" };
  const selected = first ? review : publish;
  const related = first ? publish : review;
  const cards = (
    <div className="grid gap-3">
      {[review, publish].map((ticket) => (
        <GraphNodeCard
          key={ticket.reference}
          reference={ticket.reference}
          title={ticket.title}
          aria-label={`${ticket.reference} ${ticket.meta} ${ticket.title}`}
          icon={<DesktopIcon name="Ticket" size={14} />}
          aria-pressed={selected === ticket}
          selected={selected === ticket}
          ref={selected === ticket ? active : null}
          trailing={<AvailabilityMark availability={ticket.meta} />}
          {...(view === "lane" ? { variant: "flow" as const } : {})}
          onClick={() => setFirst(ticket === review)}
        />
      ))}
    </div>
  );
  return (
    <div className="flex w-2xl max-w-full flex-wrap gap-2">
      <GraphCanvas
        label="Report dependencies"
        className="min-h-80 basis-72"
        legend={
          view === "canvas" && (
            <GraphLegend
              items={[
                { mark: "ready", label: "Ready" },
                { mark: "blocked", label: "Blocked" },
              ]}
            />
          )
        }
        zoom={
          view === "canvas" && (
            <ZoomControls
              min={0.8}
              max={1.2}
              zoom={zoom}
              onZoomOut={() => setZoom(zoom - 0.2)}
              onZoomIn={() => setZoom(zoom + 0.2)}
              onReset={() => setZoom(1)}
              onFit={() => setZoom(1)}
            />
          )
        }
      >
        {view === "lane" ? (
          <GraphFlowLane title="Weekly review" caption="2 tickets">
            {cards}
          </GraphFlowLane>
        ) : view === "island" ? (
          <div className="relative h-64">
            <GraphIsland
              title="Weekly review"
              caption="2 tickets"
              onSelect={() => active.current?.focus()}
            />
            <div className="absolute inset-x-0 top-14 grid justify-center">
              {cards}
            </div>
          </div>
        ) : (
          <div className="grid h-80 place-items-center overflow-auto">
            <div style={{ transform: "scale(" + zoom + ")" }}>{cards}</div>
          </div>
        )}
      </GraphCanvas>
      <GraphPanel
        label="Selected ticket"
        className="max-w-full"
        footer={
          <GraphPanelActions
            openLabel="Open ticket"
            centerLabel="Focus card"
            onCenter={() => active.current?.focus()}
          />
        }
      >
        <GraphPanelHead
          icon={<DesktopIcon name="Ticket" size={14} />}
          eyebrow={selected.reference}
          title={selected.title}
          caption={selected.meta}
        />
        <GraphPanelSection title={first ? "Blocks" : "Blocked by"} count={1}>
          <GraphRow
            icon={<DesktopIcon name="Ticket" />}
            label={`${related.reference} ${related.meta} ${related.title}`}
            reference={related.reference}
            title={related.title}
            caption={related.meta}
            onClick={() => setFirst(!first)}
          />
        </GraphPanelSection>
      </GraphPanel>
    </div>
  );
}

const meta = {
  title: "Components/Graph kit",
  component: Dependencies,
  subcomponents: {
    GraphCanvas,
    GraphLegend,
    GraphNodeCard,
    GraphPanel,
    GraphPanelHead,
    GraphPanelSection,
    GraphPanelActions,
    GraphRow,
    ZoomControls,
    AvailabilityMark,
    GraphFlowLane,
    GraphIsland,
  },
  tags: ["autodocs"],
  parameters: {
    docs: {
      description: {
        component:
          "Required — expose the full title and describe status in words. Select either card with Enter and follow its relationship in the panel. Hover, selection and keyboard focus each have their own treatment. Default — use the legend for visible marks only. Zoom to either limit and then press Tab to continue through the controls. Reset using the percentage. Flexible — group related cards in a Plan island or use a Flow lane for a compact list. [Source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/graph-kit.tsx) · [Canvas and relationship list](./?path=/story/layout-patterns-canvas--inspect)",
      },
    },
  },
  args: {
    title: "Publish the weekly report for all projects in the release group",
    view: "canvas",
  },
  argTypes: {
    view: { control: "radio", options: ["canvas", "lane", "island"] },
  },
} satisfies Meta<typeof Dependencies>;
export default meta;
type Story = StoryObj<typeof meta>;
export const Selection: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-graph-kit",
    "intent-graph",
    "intent-zoom",
    "intent-dependency",
  ],
};
export const Lane: Story = { args: { view: "lane" } };
export const Island: Story = { args: { view: "island" } };
