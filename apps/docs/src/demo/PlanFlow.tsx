import type { CSSProperties } from "react";
import {
  AvailabilityMark,
  GraphNodeCard,
} from "@desktop/components/ui/graph-kit";
import { StatusIcon } from "@desktop/features/tickets/StatusIcon";
import { flowLine } from "@desktop/features/plans/flow-model";
import {
  dependentRef,
  featureRef,
  type DemoTicket,
  type Stage,
} from "./workspace";

import "./plan-flow.css";

const laneNames = ["Now", "Next", "Later"];
const captions = ["No open blockers", "Waits on Now", "Waits on Next"];
const focusChain = [featureRef, dependentRef, "T-RL10"];
const laneReferences = [
  [["T-RL14", "T-RL9", featureRef], [dependentRef], ["T-RL10"]],
  [[featureRef, "T-RL14", "T-RL9"], [dependentRef], ["T-RL10"]],
  [["T-RL14", featureRef, "T-RL9"], [dependentRef], ["T-RL10"]],
  [["T-RL14", "T-RL9", dependentRef], ["T-RL10"], []],
] as const;
// The card layout and the desktop link curves use the same row measurements.
const rowHeight = 64,
  rowGap = 5,
  rowPitch = rowHeight + rowGap;
const laneStyle = {
  "--flow-card-height": rowHeight + "px",
  "--flow-row-gap": rowGap + "px",
} as CSSProperties;
/** The desktop's line from a card to one in the next lane, across a 30 unit wide gutter. */
function linkInGutter(from: number, to: number) {
  const box = (column: number, x: number, index: number) => ({
    column,
    x,
    y: index * rowPitch,
    width: 0,
    height: rowHeight,
  });
  return flowLine({
    from: box(0, 0, from),
    to: box(1, 32, to),
    head: 0,
    rowTops: [],
    cards: [],
  });
}

/** The demo uses a fixed Flow snapshot for each stage and shares the desktop's curves.
 * Narrow lanes lead with the dependency chain and let visitors scroll to every ticket. */
export function PlanFlow({
  stage,
  tickets,
  onOpen,
}: {
  stage: Stage;
  tickets: DemoTicket[];
  onOpen: (reference: string) => void;
}) {
  const byReference = new Map(
    tickets.map((ticket) => [ticket.reference, ticket]),
  );
  const lanes = laneReferences[stage].map((lane) =>
    lane.flatMap((reference) => {
      const ticket = byReference.get(reference);
      return ticket ? [ticket] : [];
    }),
  );
  const edges = tickets.flatMap(({ reference: dependent, blocker }) =>
    blocker ? [{ blocker, dependent }] : [],
  );
  function reason(ticket: DemoTicket) {
    if (ticket.blocker) return `Waits on ${ticket.blocker}`;
    const waiting = edges.filter((edge) => edge.blocker === ticket.reference);
    return waiting.length
      ? `Blocks ${waiting.map((edge) => edge.dependent).join(", ")}`
      : "No open blockers";
  }
  const card = (ticket: DemoTicket) => (
    <GraphNodeCard
      key={ticket.reference}
      data-demo-control={ticket.reference}
      variant="flow"
      reference={ticket.reference}
      title={ticket.title}
      aria-label={undefined}
      icon={<StatusIcon status={ticket.status} size={12} />}
      trailing={<AvailabilityMark availability={ticket.availability} />}
      reason={reason(ticket)}
      selected={ticket.reference === featureRef}
      onClick={() => onOpen(ticket.reference)}
    />
  );
  return (
    <div
      className="demo-flow-scroll"
      tabIndex={0}
      role="region"
      aria-label="Plan dependency flow"
    >
      <div className="demo-flow" style={laneStyle}>
        {lanes.map((lane, i) => (
          <div className="demo-flow-lane" key={laneNames[i]}>
            <div className="demo-lane-heading">
              {laneNames[i]}
              <span>{captions[i]}</span>
            </div>
            {lane.length > 0 && (
              <>
                <div className="flow-stack">{lane.map(card)}</div>
                <div
                  className="flow-strip"
                  role="group"
                  aria-label={laneNames[i] + " tickets"}
                  onScroll={(event) => {
                    const strip = event.currentTarget;
                    strip.toggleAttribute(
                      "data-scrolled",
                      strip.scrollLeft > 3,
                    );
                  }}
                >
                  {[...lane]
                    .sort(
                      (a, b) =>
                        Number(focusChain.includes(b.reference)) -
                        Number(focusChain.includes(a.reference)),
                    )
                    .map(card)}
                </div>
              </>
            )}
            {!lane.length && (
              <span className="demo-lane-empty">No waiting tickets</span>
            )}
            {i < 2 && (
              <svg
                className="demo-flow-links"
                aria-hidden="true"
                viewBox="0 0 30 220"
                preserveAspectRatio="none"
              >
                {edges.map((edge) => {
                  const from = lane.findIndex(
                    (t) => t.reference === edge.blocker,
                  );
                  const to = lanes[i + 1]!.findIndex(
                    (t) => t.reference === edge.dependent,
                  );
                  if (from < 0 || to < 0) return null;
                  const line = linkInGutter(from, to);
                  return (
                    <g key={edge.blocker + "-" + edge.dependent}>
                      <path d={line.path} />
                      <path d={line.head} />
                    </g>
                  );
                })}
              </svg>
            )}
          </div>
        ))}
      </div>
    </div>
  );
}
