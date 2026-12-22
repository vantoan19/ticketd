import {
  useContext,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ComponentProps,
  type ReactNode,
} from "react";
import { Button } from "@/components/ui/button";
import { ChoiceList } from "@/components/ui/choice-list";
import { EmptyState } from "@/components/ui/empty-state";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import {
  AvailabilityMark,
  GraphNodeCard,
  GraphFlowLane,
  GraphNodeMenuRows,
} from "@/components/ui/graph-kit";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { graphMarkdownLink } from "@/lib/record-link";
import { Appear, DrawnPath } from "@/components/ui/motion";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { Skeleton } from "@/components/ui/skeleton";
import { Tooltip } from "@/components/ui/tooltip";
import { WaitingGate } from "@/components/ui/waiting";
import { ContextGraphNavigation } from "@/features/documents/navigation";
import {
  isPromoteClick,
  type RecordClickOptions,
} from "@/features/tabs/record-tab-navigation";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import type { FlowPlace } from "@/features/tickets/tickets-place";
import type { PlanFlowSnapshot } from "@/lib/api/plans";
import { describeFailure } from "@/lib/api/describe-failure";
import { workspaceGraphEnabled } from "@/lib/feature-availability";
import { matchesShortcut, shortcutLabel } from "@/lib/shortcuts";
import { useWaitingDelay } from "@/lib/waiting";
import { skip, useRead } from "@/lib/workspace-reads";
import { planFlowRead } from "./plan-reads";
import { connectedFlowTickets, flowLinkPath, type FlowBox } from "./flow-model";
import "./plan-flow.css";

type FlowWork = NonNullable<PlanFlowSnapshot["work"]>;
const emptyFlow: FlowWork = {
  lanes: [[], [], []],
  edges: [],
  undrawn: 0,
  tickets: {},
};

/**
 * A Flow card with its right-click menu. It takes the ref and handlers its
 * Tooltip hands it and passes them to the card, so the Tooltip and the menu
 * share one button.
 */
function FlowCard({
  menu,
  ...props
}: ComponentProps<typeof GraphNodeCard> & { menu: () => ReactNode }) {
  return (
    <ContextMenuTarget
      label={`${props.reference ?? "Ticket"} actions`}
      ring="card"
      selected={!!props.selected}
      menu={menu}
    >
      <GraphNodeCard {...props} />
    </ContextMenuTarget>
  );
}

function flowReason(ticket: FlowWork["tickets"][string] | undefined) {
  if (ticket?.waits_on.length) {
    const blockers = ticket.waits_on.map((blocker) => {
      const notes = [
        ...(!blocker.inside_plan ? ["outside this Plan"] : []),
        ...(blocker.status === "Canceled" || blocker.status === "Duplicate"
          ? [blocker.status]
          : []),
      ];
      return blocker.reference + (notes.length ? ` (${notes.join(", ")})` : "");
    });
    return `Waits on ${blockers.join(", ")}${ticket.cycle ? " (they block each other)" : ""}`;
  }
  return ticket?.blocks.length
    ? `Blocks ${ticket.blocks.join(", ")}`
    : "No open blockers";
}

const names = ["Can start", "After one step", "Later"];
const captions = [
  "No open blockers",
  "One layer of blockers",
  "Longer chains or cycles",
];

/** Cascade steps between lanes (about 70ms), and from a heading to its first ticket. */
const LANE_STEPS = 3;
const FIRST_TICKET_STEPS = 2;

export function PlanFlow({
  id,
  active = true,
  openTicket = null,
  readPlace,
  onPlaceChange,
  emptyPlan,
  onOpen,
}: {
  id: string;
  active?: boolean;
  /** The ticket currently open beside Flow, if any; keeps its card highlighted. */
  openTicket?: string | null;
  readPlace?: () => FlowPlace | undefined;
  onPlaceChange?: (place: FlowPlace) => void;
  emptyPlan?: ReactNode;
  onOpen: (reference: string, options?: RecordClickOptions) => void;
}) {
  const [selected, setSelected] = useState<string | null>(
    () => openTicket ?? readPlace?.()?.selected ?? null,
  );
  const [branch, setBranch] = useState(() => readPlace?.()?.branch);
  const [finding, setFinding] = useState(false);
  const pendingFocus = useRef<string | null>(null);
  const findOpener = useRef<HTMLButtonElement | null>(null);
  const [seenOpenTicket, setSeenOpenTicket] = useState<string | null>(
    openTicket,
  );
  if (seenOpenTicket !== openTicket) {
    setSeenOpenTicket(openTicket);
    if (openTicket) setSelected(openTicket);
  }
  const graphNavigation = useContext(ContextGraphNavigation);
  const openGraph = workspaceGraphEnabled ? graphNavigation : null;
  const hasFullGraph = openGraph !== null;
  const read = useRead(planFlowRead, id ? id : skip, { active });
  const rawSnapshot = read.value ?? null;
  const omitted = Boolean(rawSnapshot?.omitted);
  const snapshot = rawSnapshot && !rawSnapshot.omitted ? rawSnapshot : null;
  const failure = omitted
    ? {
        ...describeFailure(
          new Error("Flow window exceeded"),
          "load this Plan’s Flow",
        ),
        sentence: hasFullGraph
          ? "This Plan exceeds the complete Flow window (500 tickets or 50 blockers per ticket). Use List to page its members, or open the full graph."
          : "This Plan exceeds the complete Flow window (500 tickets or 50 blockers per ticket). Use List to page its members.",
      }
    : read.failure;
  const waiting = useWaitingDelay(!snapshot && !failure, id);
  const scrollRef = useRef<HTMLDivElement>(null);
  const restored = useRef(false);
  const selectedRef = useRef(selected);
  useLayoutEffect(() => {
    selectedRef.current = selected;
  }, [selected]);
  const remember = (
    reference: string | null,
    nextBranch: FlowPlace["branch"],
  ) => {
    const scroll = scrollRef.current;
    onPlaceChange?.({
      selected: reference,
      scroll: scroll?.scrollTop ?? 0,
      ...(scroll?.scrollLeft && { left: scroll.scrollLeft }),
      ...(nextBranch && { branch: nextBranch }),
    });
  };
  const selectCard = (
    reference: string,
    nextBranch: FlowPlace["branch"] | null = branch,
  ) => {
    setSelected(reference);
    selectedRef.current = reference;
    remember(reference, nextBranch ?? undefined);
  };
  const frame = useRef<HTMLDivElement>(null);
  const cards = useRef(new Map<string, HTMLButtonElement>());
  const remeasure = useRef<(() => void) | null>(null);
  const [lines, setLines] = useState<
    { key: string; d: string; edge: FlowWork["edges"][number] }[]
  >([]);
  const work = snapshot?.work ?? emptyFlow;
  const allFlow = useMemo(() => {
    const members = new Map(
      snapshot?.members.map((ticket) => [ticket.reference, ticket]),
    );
    return {
      ...work,
      lanes: work.lanes.map((lane) =>
        lane.flatMap((reference) => {
          const ticket = members.get(reference);
          return ticket
            ? [{ ...ticket, reason: flowReason(work.tickets[reference]) }]
            : [];
        }),
      ),
    };
  }, [snapshot, work]);
  const flow = useMemo(() => {
    if (!branch) return allFlow;
    const members = new Set(branch.members);
    return {
      ...allFlow,
      lanes: allFlow.lanes.map((lane) =>
        lane.filter((ticket) => members.has(ticket.reference)),
      ),
      edges: allFlow.edges.filter(
        ({ blocker, dependent }) =>
          members.has(blocker) && members.has(dependent),
      ),
    };
  }, [allFlow, branch]);
  const hasLater = Boolean(flow.lanes[2]?.length);
  const ordered = flow.lanes.flat();
  const shownSelected = ordered.some((item) => item.reference === selected)
    ? selected
    : null;
  const focusCard = (reference: string) => {
    const card = cards.current.get(reference);
    card?.focus({ preventScroll: true });
    card?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  };
  const changeBranch = (
    nextBranch: FlowPlace["branch"],
    reference: string | null,
  ) => {
    pendingFocus.current = reference;
    setBranch(nextBranch);
    if (reference) selectCard(reference, nextBranch ?? null);
    else remember(selectedRef.current, nextBranch);
  };
  useLayoutEffect(() => {
    if (!active) {
      restored.current = false;
      return;
    }
    if (!snapshot || restored.current) return;
    restored.current = true;
    const saved = readPlace?.();
    if (scrollRef.current && saved) {
      scrollRef.current.scrollTop = saved.scroll;
      scrollRef.current.scrollLeft = saved.left ?? 0;
    }
  }, [active, snapshot, readPlace]);
  useLayoutEffect(() => {
    const reference = pendingFocus.current;
    if (reference) {
      pendingFocus.current = null;
      focusCard(reference);
    }
  }, [flow]);
  useLayoutEffect(() => {
    const element = frame.current;
    if (!element || !active) return;
    const laneOf = new Map(
      flow.lanes.flatMap((lane, index) =>
        lane.map((ticket) => [ticket.reference, index] as const),
      ),
    );
    let pendingFrame: number | null = null;
    const measure = () => {
      pendingFrame = null;
      if (!flow.edges.length) {
        setLines((previous) => (previous.length ? [] : previous));
        return;
      }
      const bounds = element.getBoundingClientRect();
      const boxes = new Map<string, FlowBox>();
      const boxOf = (reference: string) => {
        const measured = boxes.get(reference);
        if (measured) return measured;
        const rect = cards.current.get(reference)?.getBoundingClientRect();
        if (!rect) return;
        const box = {
          left: rect.left - bounds.left,
          right: rect.right - bounds.left,
          top: rect.top - bounds.top,
          bottom: rect.bottom - bounds.top,
        };
        boxes.set(reference, box);
        return box;
      };
      const next = flow.edges.flatMap((edge) => {
        const source = boxOf(edge.blocker);
        const target = boxOf(edge.dependent);
        // Cycles and same-lane relationships are explained on the cards; Flow never points left.
        if (!source || !target || target.left <= source.right) return [];
        // A link that skips a lane goes around the cards of the lanes it skips.
        const between = flow.lanes
          .slice(
            (laneOf.get(edge.blocker) ?? 0) + 1,
            laneOf.get(edge.dependent) ?? 0,
          )
          .flatMap((lane) =>
            lane.flatMap((ticket) => {
              const box = boxOf(ticket.reference);
              return box ? [box] : [];
            }),
          );
        return [
          {
            key: `${edge.blocker}:${edge.dependent}`,
            d: flowLinkPath(source, target, between),
            edge,
          },
        ];
      });
      setLines((previous) =>
        previous.length === next.length &&
        previous.every(
          (line, index) =>
            line.key === next[index]?.key && line.d === next[index]?.d,
        )
          ? previous
          : next,
      );
    };
    const schedule = () => {
      if (pendingFrame === null) pendingFrame = requestAnimationFrame(measure);
    };
    // Mount the paths with the cards so their draw delay starts on the first paint.
    measure();
    const observer = flow.edges.length ? new ResizeObserver(schedule) : null;
    if (observer) {
      // Transforms do not report a resize. Measure again as cards finish rising.
      remeasure.current = schedule;
      observer.observe(element);
      for (const card of cards.current.values()) observer.observe(card);
    }
    return () => {
      remeasure.current = null;
      observer?.disconnect();
      if (pendingFrame !== null) cancelAnimationFrame(pendingFrame);
    };
  }, [active, flow, id]);
  if (snapshot?.members.length === 0 && emptyPlan)
    return (
      <section aria-label="Plan Flow" className="overflow-auto">
        {emptyPlan}
      </section>
    );
  return (
    <section
      className="plan-flow"
      aria-label="Plan Flow"
      aria-busy={!snapshot && !failure}
    >
      {snapshot && failure && (
        <FailureAlert
          size="compact"
          failure={failure}
          onRetry={() => void read.retry()}
        />
      )}
      <div
        className="plan-flow-scroll"
        ref={scrollRef}
        onScroll={() => {
          if (!restored.current) return;
          remember(selectedRef.current, branch);
        }}
      >
        <div
          className="plan-flow-lanes"
          data-has-later={hasLater || undefined}
          ref={frame}
        >
          <svg
            className="plan-flow-edges ui-graph-flow-edges"
            aria-hidden="true"
          >
            <defs>
              <marker
                id="flow-arrow"
                markerWidth="6"
                markerHeight="6"
                refX="6"
                refY="3"
                orient="auto"
              >
                <path d="M0 0L6 3L0 6Z" />
              </marker>
              <marker
                id="flow-arrow-hot"
                markerWidth="6"
                markerHeight="6"
                refX="6"
                refY="3"
                orient="auto"
              >
                <path d="M0 0L6 3L0 6Z" />
              </marker>
            </defs>
            {lines.map(({ key, d, edge }) => {
              const hot =
                edge.blocker === shownSelected ||
                edge.dependent === shownSelected;
              return (
                <DrawnPath
                  key={key}
                  data-edge={key}
                  data-hot={hot || undefined}
                  d={d}
                  markerEnd={`url(#flow-arrow${hot ? "-hot" : ""})`}
                />
              );
            })}
          </svg>
          {flow.lanes.slice(0, hasLater ? 3 : 2).map((lane, index) => (
            <GraphFlowLane
              key={names[index]}
              index={index * LANE_STEPS}
              title={names[index]!}
              caption={`${captions[index]} · ${snapshot ? lane.length : "…"}`}
            >
              {!snapshot && !failure && (
                <WaitingGate when={waiting}>
                  <div className="plan-flow-placeholder">
                    <Skeleton className="h-full w-full" />
                  </div>
                </WaitingGate>
              )}
              {lane.map((ticket, row) => (
                <Appear
                  key={ticket.reference}
                  index={index * LANE_STEPS + FIRST_TICKET_STEPS + row}
                  onAnimationComplete={() => remeasure.current?.()}
                >
                  <Tooltip
                    content={`${ticket.reference}: ${ticket.title}. ${ticket.reason}. Enter to open.`}
                    shortcut={shortcutLabel("flow-open")}
                  >
                    <FlowCard
                      variant="flow"
                      menu={() => (
                        <GraphNodeMenuRows
                          open={{
                            key: "↵",
                            onSelect: () => {
                              selectCard(ticket.reference);
                              onOpen(ticket.reference);
                            },
                          }}
                          reference={ticket.reference}
                          markdownLink={graphMarkdownLink(
                            "ticket",
                            ticket.reference,
                            ticket.reference,
                          )}
                        />
                      )}
                      aria-pressed={shownSelected === ticket.reference}
                      aria-keyshortcuts="ArrowUp ArrowDown ArrowLeft ArrowRight Home End / Enter"
                      tabIndex={
                        (shownSelected ?? ordered[0]?.reference) ===
                        ticket.reference
                          ? 0
                          : -1
                      }
                      ref={(node) => {
                        if (node) cards.current.set(ticket.reference, node);
                        else cards.current.delete(ticket.reference);
                      }}
                      reference={ticket.reference}
                      title={ticket.title}
                      icon={<StatusIcon status={ticket.status} decorative />}
                      {...(ticket.status !== "Todo" && { meta: ticket.status })}
                      trailing={
                        <AvailabilityMark availability={ticket.availability} />
                      }
                      aria-description={ticket.reason}
                      reason={ticket.reason}
                      selected={shownSelected === ticket.reference}
                      onClick={(event) => {
                        selectCard(ticket.reference);
                        if (isPromoteClick(event)) {
                          onOpen(ticket.reference, {
                            promote: true,
                            title: ticket.title,
                          });
                        }
                      }}
                      onDoubleClick={() => {
                        selectCard(ticket.reference);
                        onOpen(ticket.reference, { title: ticket.title });
                      }}
                      onKeyDown={(event) => {
                        if (event.metaKey || event.ctrlKey || event.altKey)
                          return;
                        if (
                          matchesShortcut(event, "flow-full-graph") &&
                          openGraph
                        ) {
                          event.preventDefault();
                          openGraph(id, { workspacePlan: id });
                        } else if (matchesShortcut(event, "flow-find")) {
                          event.preventDefault();
                          findOpener.current = event.currentTarget;
                          setFinding(true);
                        } else if (matchesShortcut(event, "flow-open")) {
                          event.preventDefault();
                          selectCard(ticket.reference);
                          onOpen(ticket.reference);
                        } else if (matchesShortcut(event, "flow-move")) {
                          event.preventDefault();
                          const reference = ticket.reference;
                          let next: string | undefined;
                          switch (event.key) {
                            case "Home":
                              next = ordered[0]?.reference;
                              break;
                            case "End":
                              next = ordered.at(-1)?.reference;
                              break;
                            case "ArrowRight":
                              next = flow.edges.find(
                                (edge) => edge.blocker === reference,
                              )?.dependent;
                              break;
                            case "ArrowLeft":
                              next = flow.edges.find(
                                (edge) => edge.dependent === reference,
                              )?.blocker;
                              break;
                            default: {
                              const direction = ["k", "arrowup"].includes(
                                event.key.toLowerCase(),
                              )
                                ? -1
                                : 1;
                              const index = ordered.findIndex(
                                (item) => item.reference === reference,
                              );
                              next = ordered[index + direction]?.reference;
                            }
                          }
                          if (next) {
                            selectCard(next);
                            cards.current.get(next)?.focus();
                          }
                        }
                      }}
                    />
                  </Tooltip>
                </Appear>
              ))}
            </GraphFlowLane>
          ))}
          {!snapshot && !failure && (
            <WaitingGate when={waiting}>
              <span role="status" className="sr-only">
                Loading Flow…
              </span>
            </WaitingGate>
          )}
          {!snapshot && failure && (
            <div className="plan-flow-notice">
              <FailureState
                failure={failure}
                onRetry={() => void read.retry()}
              />
            </div>
          )}
          {snapshot && !ordered.length && !failure && (
            <div className="plan-flow-notice">
              <EmptyState
                title={
                  branch
                    ? "No open tickets in this branch"
                    : "No open tickets in this Plan"
                }
                description="Flow shows the work remaining. Done, Canceled and Duplicate tickets are in List."
              />
            </div>
          )}
        </div>
      </div>
      <footer className="plan-flow-footer ui-graph-flow-footer">
        <span>→ blocks</span>
        <span>
          A ticket moves left as its blockers finish.
          {!branch &&
            flow.undrawn > 0 &&
            ` ${flow.undrawn === 1 ? "1 link inside a lane isn’t" : `${flow.undrawn} links inside a lane aren’t`} drawn; each card says what it waits on.`}
        </span>
        {branch && snapshot && (
          <span>
            Branch at {branch.origin} · {ordered.length} open ·{" "}
            {
              snapshot.members.filter((ticket) => ticket.status === "Done")
                .length
            }{" "}
            of {snapshot.members.length} done in the Plan
          </span>
        )}
        <div className="plan-flow-actions">
          {allFlow.lanes.some((lane) => lane.length > 0) && (
            <Popover open={finding} onOpenChange={setFinding}>
              <Tooltip
                content="Find a ticket by title or reference"
                shortcut={shortcutLabel("flow-find")}
              >
                <PopoverTrigger asChild>
                  <Button variant="ghost" size="sm" aria-keyshortcuts="/">
                    Find in Flow
                  </Button>
                </PopoverTrigger>
              </Tooltip>
              <PopoverContent
                variant="list"
                align="end"
                aria-label="Find in Flow"
                onCloseAutoFocus={(event) => {
                  const opener = findOpener.current;
                  findOpener.current = null;
                  if (
                    opener &&
                    (document.activeElement === document.body ||
                      (event.target instanceof Node &&
                        event.target.contains(document.activeElement)))
                  ) {
                    event.preventDefault();
                    opener.focus({ preventScroll: true });
                  }
                }}
              >
                <ChoiceList
                  label="Find in Flow"
                  searchPlaceholder="Find in Flow"
                  groups={allFlow.lanes.flat().map((ticket) => ({
                    value: ticket.reference,
                    reference: ticket.reference,
                    label: ticket.title,
                  }))}
                  onSelect={(reference) => {
                    findOpener.current = null;
                    setFinding(false);
                    if (branch && !cards.current.has(reference))
                      changeBranch(undefined, reference);
                    else {
                      selectCard(reference);
                      focusCard(reference);
                    }
                  }}
                />
              </PopoverContent>
            </Popover>
          )}
          {shownSelected && (
            <Button
              variant="ghost"
              size="sm"
              onClick={() => focusCard(shownSelected)}
            >
              Locate {shownSelected}
            </Button>
          )}
          {(branch || shownSelected) && (
            <Button
              variant="ghost"
              size="sm"
              onClick={() => {
                if (branch) changeBranch(undefined, shownSelected);
                else if (shownSelected)
                  changeBranch(
                    {
                      origin: shownSelected,
                      members: connectedFlowTickets(shownSelected, flow.edges),
                    },
                    shownSelected,
                  );
              }}
            >
              {branch ? "Show all" : "Focus branch"}
            </Button>
          )}
        </div>
        {openGraph && (
          <Tooltip
            content="Open Workspace graph filtered to this Plan"
            shortcut={shortcutLabel("flow-full-graph")}
          >
            <Button
              variant="link"
              size="sm"
              onClick={() => openGraph(id, { workspacePlan: id })}
            >
              Open the full graph
            </Button>
          </Tooltip>
        )}
      </footer>
    </section>
  );
}
