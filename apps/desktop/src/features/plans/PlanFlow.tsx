import {
  memo,
  type ComponentProps,
  useCallback,
  useContext,
  useId,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type MouseEvent,
  type ReactNode,
} from "react";
import { Button } from "@/components/ui/button";
import { ChoiceList } from "@/components/ui/choice-list";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { EmptyState } from "@/components/ui/empty-state";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import { GraphNodeMenuRows } from "@/components/ui/graph-kit";
import { IconButton } from "@/components/ui/icon-button";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { Skeleton } from "@/components/ui/skeleton";
import { Tooltip } from "@/components/ui/tooltip";
import { WaitingGate } from "@/components/ui/waiting";
import {
  EMPTY_AGENTS,
  liveTicketAgents,
  ticketAgentRequests,
  type TicketAgent,
} from "@/features/chats/ticket-agents";
import { useTicketAgentDigest } from "@/features/chats/use-ticket-agents";
import { ContextGraphNavigation } from "@/features/documents/navigation";
import {
  isPromoteClick,
  type RecordClickOptions,
} from "@/features/tabs/record-tab-navigation";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { TicketAgentSignal } from "@/features/tickets/TicketAgentSignal";
import type { FlowPlace } from "@/features/tickets/tickets-place";
import { describeFailure } from "@/lib/api/describe-failure";
import type { PlanFlowSnapshot } from "@/lib/api/plans";
import { workspaceGraphEnabled } from "@/lib/feature-availability";
import { graphMarkdownLink } from "@/lib/record-link";
import { matchesShortcut, shortcutLabel } from "@/lib/shortcuts";
import { useWaitingDelay } from "@/lib/waiting";
import { skip, useRead } from "@/lib/workspace-reads";
import {
  bucketFlowCards,
  buildFlowMap,
  flowBranch,
  flowColumns,
  flowLine,
  flowWhy,
  layoutFlow,
  type FlowBox,
  type FlowItem,
  type FlowSlot,
} from "./flow-model";
import { planFlowRead } from "./plan-reads";
import "./plan-flow.css";

type FlowWork = NonNullable<PlanFlowSnapshot["work"]>;
const emptyWork: FlowWork = {
  lanes: [[], [], []],
  edges: [],
  undrawn: 0,
  tickets: {},
};

const names = ["Now", "Next", "Later"];
const captions = [
  "No open blockers",
  "One step away",
  "Two or more steps away",
];
const countedGroups = [
  "In progress",
  "In review",
  "Ready",
  "Blocked",
  "Held by source",
];

type Measured = {
  height: number;
  slots: Map<string, FlowSlot>;
  head: number;
  rowTops: number[];
  cards: Map<string, FlowBox>;
};
const unmeasured: Measured = {
  height: 0,
  slots: new Map(),
  head: 0,
  rowTops: [],
  cards: new Map(),
};

function sameLayout(left: Measured, right: Measured) {
  return (
    left.height === right.height &&
    left.head === right.head &&
    left.cards.size === right.cards.size &&
    [...left.cards].every(([reference, box]) => {
      const other = right.cards.get(reference);
      return (
        other &&
        box.x === other.x &&
        box.y === other.y &&
        box.width === other.width &&
        box.height === other.height
      );
    })
  );
}

function GroupMark({ group, status }: { group: string; status: string }) {
  return group === "Blocked" ? (
    <DesktopIcon name="CircleSlash" size={14} />
  ) : (
    <StatusIcon status={status} decorative />
  );
}

/**
 * A card with its right-click menu. It takes the ref and handlers its Tooltip
 * hands it and passes them on, so both share one button.
 */
function FlowButton({
  menu,
  label,
  ...props
}: ComponentProps<"button"> & { label: string; menu: () => ReactNode }) {
  return (
    <ContextMenuTarget
      label={label}
      ring="card"
      selected={props["aria-pressed"] === true}
      menu={menu}
    >
      <button {...props} />
    </ContextMenuTarget>
  );
}

// Only the cards whose own state changes rerender while selection moves.
const FlowCard = memo(function FlowCard({
  item,
  agents,
  selected,
  adjacent,
  tabStop,
  top,
  registerCard,
  selectCard,
  onOpen,
  onKeyDown,
}: {
  item: FlowItem;
  agents: readonly TicketAgent[];
  selected: boolean;
  adjacent: boolean;
  tabStop: boolean;
  top: number;
  registerCard: (reference: string, node: HTMLButtonElement | null) => void;
  selectCard: (reference: string) => void;
  onOpen: (reference: string, options?: RecordClickOptions) => void;
  onKeyDown: (
    event: KeyboardEvent<HTMLButtonElement>,
    reference: string,
  ) => void;
}) {
  const { reference, title, status, group } = item;
  const why = flowWhy(item);
  const nameId = useId();
  const setCard = useCallback(
    (node: HTMLButtonElement | null) => registerCard(reference, node),
    [reference, registerCard],
  );
  const open = (options?: RecordClickOptions) => {
    selectCard(reference);
    if (options) onOpen(reference, options);
    else onOpen(reference);
  };
  return (
    <Tooltip
      content={`${title} · ${why}`}
      shortcut={shortcutLabel("flow-open")}
      deferKeyboardFocus
    >
      <FlowButton
        label={`${reference} actions`}
        menu={() => (
          <GraphNodeMenuRows
            open={{ key: "↵", onSelect: () => open() }}
            reference={reference}
            markdownLink={graphMarkdownLink("ticket", reference, reference)}
          />
        )}
        type="button"
        className="plan-map-card"
        ref={setCard}
        style={{ top }}
        data-step={reference}
        data-adjacent={adjacent || undefined}
        aria-labelledby={`${nameId}-reference ${nameId}-title`}
        aria-description={`${group}. ${why}. Enter to open.`}
        aria-pressed={selected}
        aria-keyshortcuts="ArrowUp ArrowDown ArrowLeft ArrowRight Home End / Enter"
        tabIndex={tabStop ? 0 : -1}
        onClick={(event: MouseEvent) => {
          selectCard(reference);
          if (isPromoteClick(event))
            onOpen(reference, { promote: true, title });
        }}
        onDoubleClick={() => open({ title })}
        onKeyDown={(event) => onKeyDown(event, reference)}
      >
        <span className="plan-map-meta">
          <span id={`${nameId}-reference`}>{reference}</span>
          <span data-group={group}>
            <GroupMark group={group} status={status} />
            {agents.length ? (
              <TicketAgentSignal
                agents={agents}
                requests={ticketAgentRequests(agents)}
              />
            ) : (
              group
            )}
          </span>
        </span>
        <strong id={`${nameId}-title`}>{title}</strong>
        <span className="plan-map-why">
          {item.waitsOn.length ? (
            <DesktopIcon name="CornerDownRight" size={14} />
          ) : item.down.length ? (
            <DesktopIcon name="ArrowRight" size={14} />
          ) : null}
          {why}
        </span>
      </FlowButton>
    </Tooltip>
  );
});

type FlowLink = {
  reference: string;
  title: string;
  status: string;
  group: string;
  outside?: boolean;
};

function moveInList(event: KeyboardEvent<HTMLButtonElement>) {
  if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
  event.preventDefault();
  const next =
    event.key === "ArrowDown"
      ? event.currentTarget.nextElementSibling
      : event.currentTarget.previousElementSibling;
  if (next instanceof HTMLElement) next.focus();
}

/** "Needs" and "Unlocks" in the bar below: names for two, a list for more. */
function FlowLinks({
  word,
  reference,
  links,
  onGo,
}: {
  word: "Needs" | "Unlocks";
  reference: string;
  links: FlowLink[];
  onGo: (link: FlowLink) => void;
}) {
  const [open, setOpen] = useState(false);
  if (!links.length) return null;
  if (links.length < 3)
    return (
      <>
        <span>{word}</span>
        {links.map((link) => (
          <Tooltip key={link.reference} content={link.title}>
            <button type="button" onClick={() => onGo(link)}>
              {link.reference}
              {link.outside && <i>outside Plan</i>}
            </button>
          </Tooltip>
        ))}
      </>
    );
  return (
    <>
      <span>{word}</span>
      <Popover open={open} onOpenChange={setOpen}>
        <PopoverTrigger asChild>
          <button type="button">{`${links.length} tickets`}</button>
        </PopoverTrigger>
        <PopoverContent variant="bar" side="top" align="start">
          <div className="plan-map-list">
            <p className="plan-map-list-title">
              {reference} {word === "Needs" ? "waits for" : "unlocks"}
            </p>
            <div className="q-scroll">
              {links.map((link) => (
                <button
                  type="button"
                  key={link.reference}
                  data-jump={link.reference}
                  onKeyDown={moveInList}
                  onClick={() => {
                    setOpen(false);
                    onGo(link);
                  }}
                >
                  <GroupMark group={link.group} status={link.status} />
                  <small>{link.reference}</small>
                  <span>{link.title}</span>
                  {link.outside && <i>outside Plan</i>}
                </button>
              ))}
            </div>
          </div>
        </PopoverContent>
      </Popover>
    </>
  );
}

export function PlanFlow({
  id,
  active = true,
  openTicket = null,
  tickets,
  readPlace,
  onPlaceChange,
  emptyPlan,
  onOpen,
}: {
  id: string;
  active?: boolean;
  /** The ticket currently open beside Flow, if any; keeps its card highlighted. */
  openTicket?: string | null;
  /** The Plan's members, for the ids that running agents are listed under. */
  tickets?:
    ReadonlyArray<{ id?: string | undefined; reference: string }> | undefined;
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
  const headingId = useId();
  const pendingReveal = useRef<string | null>(null);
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
  const digest = useTicketAgentDigest();
  const ids = useMemo(
    () => new Map(tickets?.map((ticket) => [ticket.reference, ticket.id])),
    [tickets],
  );
  const liveAgentsByRef = useMemo(() => {
    const byRef = new Map<string, readonly TicketAgent[]>();
    if (!digest) return byRef;
    for (const [reference, ticketId] of ids) {
      if (!ticketId) continue;
      const live = liveTicketAgents(digest.get(ticketId));
      if (live.length > 0) byRef.set(reference, live);
    }
    return byRef;
  }, [digest, ids]);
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

  const map = useMemo(
    () => buildFlowMap(snapshot?.members ?? [], snapshot?.work ?? emptyWork),
    [snapshot],
  );
  const origin = branch ? map.byReference.get(branch.origin) : undefined;
  const flow = useMemo(
    () =>
      flowColumns(
        map,
        branch ? (origin ? flowBranch(origin) : new Set()) : undefined,
      ),
    [map, branch, origin],
  );
  const { ordered } = flow;
  const shownSelected = ordered.some((item) => item.reference === selected)
    ? selected
    : null;
  // With nothing chosen: the review that holds other work back, else the first.
  const current =
    (shownSelected ? map.byReference.get(shownSelected) : undefined) ??
    ordered.find((item) => item.status === "In review" && item.down.length) ??
    ordered[0];
  const adjacent = useMemo(
    () => new Set(current ? [...current.up, ...current.down] : []),
    [current],
  );
  const branchSize = current ? flowBranch(current).size : 0;

  const scrollRef = useRef<HTMLDivElement>(null);
  const gridRef = useRef<HTMLDivElement>(null);
  const linesRef = useRef<SVGSVGElement>(null);
  const restored = useRef(false);
  const revealed = useRef(false);
  const cards = useRef(new Map<string, HTMLButtonElement>());
  const registerCard = useCallback(
    (reference: string, node: HTMLButtonElement | null) => {
      if (node) cards.current.set(reference, node);
      else cards.current.delete(reference);
    },
    [],
  );
  const selectedRef = useRef(selected);
  useLayoutEffect(() => {
    selectedRef.current = selected;
  }, [selected]);
  const remember = useCallback(
    (reference: string | null, nextBranch: FlowPlace["branch"]) => {
      const scroll = scrollRef.current;
      onPlaceChange?.({
        selected: reference,
        scroll: scroll?.scrollTop ?? 0,
        ...(scroll?.scrollLeft && { left: scroll.scrollLeft }),
        ...(nextBranch && { branch: nextBranch }),
      });
    },
    [onPlaceChange],
  );
  const selectCard = useCallback(
    (reference: string, nextBranch: FlowPlace["branch"] | null = branch) => {
      setSelected(reference);
      selectedRef.current = reference;
      remember(reference, nextBranch ?? undefined);
    },
    [branch, remember],
  );

  const [layout, setLayout] = useState<Measured>(unmeasured);
  const [scrollTop, setScrollTop] = useState(0);
  useLayoutEffect(() => {
    const scroll = scrollRef.current;
    const grid = gridRef.current;
    if (!scroll || !grid || !active || !ordered.length) return;
    let pending: number | null = null;
    const measure = () => {
      pending = null;
      const head =
        grid.querySelector<HTMLElement>(".plan-map-head")?.offsetHeight ?? 0;
      const measured = ordered.flatMap((item) => {
        const node = cards.current.get(item.reference);
        const stack = node?.parentElement;
        if (!node || !stack) return [];
        return [
          {
            reference: item.reference,
            column: item.column,
            ...flow.spans.get(item.reference)!,
            height: node.offsetHeight,
            width: node.offsetWidth,
            x:
              node.offsetLeft +
              stack.offsetLeft +
              (stack.parentElement?.offsetLeft ?? 0),
          },
        ];
      });
      const placed = layoutFlow(
        measured,
        flow.rows,
        scroll.clientHeight - head - 42,
      );
      const next: Measured = {
        height: placed.height,
        head,
        rowTops: placed.rowTops,
        slots: placed.slots,
        cards: new Map(
          measured.map(({ reference, column, x, width, height }) => [
            reference,
            {
              column,
              x,
              width,
              height,
              y: placed.slots.get(reference)!.top,
            },
          ]),
        ),
      };
      setLayout((previous) => (sameLayout(previous, next) ? previous : next));
    };
    measure();
    const observer = new ResizeObserver(() => {
      if (pending === null) pending = requestAnimationFrame(measure);
    });
    observer.observe(scroll);
    for (const well of grid.querySelectorAll(".plan-map-well"))
      observer.observe(well);
    return () => {
      observer.disconnect();
      if (pending !== null) cancelAnimationFrame(pending);
    };
  }, [active, flow, ordered, digest]);

  const followingSlots = useMemo(() => {
    const slots: FlowSlot[] = [];
    for (const slot of layout.slots.values()) {
      if (slot.follows) slots.push(slot);
    }
    return slots;
  }, [layout.slots]);
  const hasFollowingSlot = followingSlots.length > 0;

  /** Where a card stands now: a tall parent follows the scroll within its rows. */
  const topOf = useCallback(
    (reference: string) => {
      const slot = layout.slots.get(reference);
      if (!slot) return 0;
      if (!slot.follows) return slot.top;
      return Math.max(
        slot.min,
        Math.min(slot.max, scrollTop ? scrollTop + 4 : 0),
      );
    },
    [layout, scrollTop],
  );

  const edgeGeometry = useMemo(() => {
    const boxes = new Map<string, FlowBox>();
    for (const [reference, box] of layout.cards) {
      boxes.set(reference, { ...box, y: topOf(reference) });
    }
    const cardsByColumn = bucketFlowCards(boxes.values());
    const result: Array<{
      key: string;
      blocker: string;
      dependent: string;
      path: string;
      tail: [number, number];
      head: string;
    }> = [];
    for (const { blocker, dependent } of snapshot?.work?.edges ?? []) {
      const from = boxes.get(blocker);
      const to = boxes.get(dependent);
      if (!from || !to) continue;
      result.push({
        key: `${blocker}:${dependent}`,
        blocker,
        dependent,
        ...flowLine({
          from,
          to,
          head: layout.head,
          rowTops: layout.rowTops,
          cardsByColumn,
        }),
      });
    }
    return result;
  }, [snapshot, layout, topOf]);

  const currentReference = current?.reference;
  const lines = useMemo(() => {
    const unlit: Array<(typeof edgeGeometry)[number] & { lit: boolean }> = [];
    const lit: Array<(typeof edgeGeometry)[number] & { lit: boolean }> = [];
    for (const edge of edgeGeometry) {
      const isLit =
        edge.blocker === currentReference ||
        edge.dependent === currentReference;
      (isLit ? lit : unlit).push({ ...edge, lit: isLit });
    }
    return unlit.concat(lit);
  }, [edgeGeometry, currentReference]);

  const groupCounts = useMemo(() => {
    const counts = new Map<string, { count: number; status: string }>();
    for (const item of map.items) {
      const existing = counts.get(item.group);
      if (existing) existing.count += 1;
      else counts.set(item.group, { count: 1, status: item.status });
    }
    return countedGroups.flatMap((group) => {
      const entry = counts.get(group);
      return entry ? [{ group, ...entry }] : [];
    });
  }, [map.items]);

  const findGroups = useMemo(
    () =>
      finding
        ? flowColumns(map).ordered.map((item) => ({
            value: item.reference,
            reference: item.reference,
            label: item.title,
          }))
        : [],
    [finding, map],
  );

  /** The lines stop at the column headings, which stay in view. */
  const clipLines = useCallback(() => {
    const scroll = scrollRef.current;
    const grid = gridRef.current;
    if (!scroll || !grid || !linesRef.current) return;
    linesRef.current.style.clipPath = `inset(${Math.max(0, scroll.scrollTop - grid.offsetTop + layout.head)}px 0 0 0)`;
  }, [layout.head]);
  useLayoutEffect(clipLines, [clipLines, lines]);

  const reveal = useCallback(
    (reference: string, { center = false, focus = false } = {}) => {
      const card = cards.current.get(reference);
      const scroll = scrollRef.current;
      const grid = gridRef.current;
      if (!card || !scroll || !grid) return;
      if (focus) card.focus({ preventScroll: true });
      const stack = card.parentElement!;
      const head =
        grid.querySelector<HTMLElement>(".plan-map-head")?.offsetHeight ?? 0;
      const top = card.offsetTop + grid.offsetTop;
      const bottom = top + card.offsetHeight + head;
      if (
        center ||
        scroll.scrollTop > top - 10 ||
        bottom > scroll.scrollTop + scroll.clientHeight - 10
      )
        scroll.scrollTop = Math.max(
          0,
          Math.round(top - (scroll.clientHeight - card.offsetHeight - 60) / 2),
        );
      const left =
        stack.parentElement!.offsetLeft +
        stack.offsetLeft +
        card.offsetLeft +
        grid.offsetLeft;
      if (
        left + card.offsetWidth > scroll.scrollLeft + scroll.clientWidth - 8 ||
        left < scroll.scrollLeft + 8
      )
        // Its column starts where the first one does.
        scroll.scrollLeft = Math.max(0, left - 20);
      card.scrollIntoView?.({ block: "nearest", inline: "nearest" });
    },
    [],
  );
  const goTo = useCallback(
    (reference: string) => {
      selectCard(reference);
      reveal(reference, { focus: true });
    },
    [reveal, selectCard],
  );

  useLayoutEffect(() => {
    if (!active) {
      restored.current = false;
      revealed.current = false;
      return;
    }
    // The cards have no height until they are measured: restored sooner, the
    // place clamps to the top.
    if (!snapshot || restored.current || !layout.cards.size) return;
    restored.current = true;
    const saved = readPlace?.();
    if (scrollRef.current && saved) {
      scrollRef.current.scrollTop = saved.scroll;
      scrollRef.current.scrollLeft = saved.left ?? 0;
    }
  }, [active, snapshot, layout, readPlace]);
  // A pane opening beside Flow keeps the selected card in view.
  useEffect(() => {
    const scroll = scrollRef.current;
    const reference = current?.reference;
    if (!active || !scroll || !reference) return;
    let width = scroll.clientWidth;
    const observer = new ResizeObserver(() => {
      if (scroll.clientWidth < width) reveal(reference);
      width = scroll.clientWidth;
    });
    observer.observe(scroll);
    return () => observer.disconnect();
  }, [active, current?.reference, reveal]);
  // With no scroll saved, the selected card starts in view, once it has its place.
  useLayoutEffect(() => {
    if (!layout.cards.size || revealed.current) return;
    revealed.current = true;
    if (current && !scrollRef.current?.scrollTop) reveal(current.reference);
  }, [current, layout, reveal]);
  useLayoutEffect(() => {
    const reference = pendingReveal.current;
    if (reference && cards.current.has(reference)) {
      pendingReveal.current = null;
      reveal(reference, { focus: true });
    }
  }, [flow, layout, reveal]);

  const changeBranch = useCallback(
    (nextBranch: FlowPlace["branch"], reference: string | null) => {
      pendingReveal.current = reference;
      setBranch(nextBranch);
      if (reference) selectCard(reference, nextBranch ?? null);
      else remember(selectedRef.current, nextBranch);
    },
    [remember, selectCard],
  );

  const onCardKeyDown = useCallback(
    (event: KeyboardEvent<HTMLButtonElement>, reference: string) => {
      if (event.metaKey || event.ctrlKey || event.altKey) return;
      const item = map.byReference.get(reference);
      if (!item) return;
      if (matchesShortcut(event, "flow-full-graph") && openGraph) {
        event.preventDefault();
        openGraph(id, { workspacePlan: id });
      } else if (matchesShortcut(event, "flow-find")) {
        event.preventDefault();
        setFinding(true);
      } else if (matchesShortcut(event, "flow-open")) {
        event.preventDefault();
        selectCard(reference);
        onOpen(reference);
      } else if (event.key === "Escape" && branch) {
        event.preventDefault();
        changeBranch(undefined, reference);
      } else if (matchesShortcut(event, "flow-move")) {
        event.preventDefault();
        const column = flow.columns[item.column]!;
        const row = column.indexOf(item);
        const at = ordered.indexOf(item);
        const next = {
          arrowdown: column[row + 1],
          arrowup: column[row - 1],
          arrowleft: item.up[0],
          arrowright: item.down[0],
          home: ordered[0],
          end: ordered.at(-1),
          j: ordered[at + 1],
          k: ordered[at - 1],
        }[event.key.toLowerCase()];
        if (next && ordered.includes(next)) goTo(next.reference);
      }
    },
    [
      branch,
      changeBranch,
      flow,
      goTo,
      id,
      map,
      onOpen,
      openGraph,
      ordered,
      selectCard,
    ],
  );

  if (snapshot?.members.length === 0 && emptyPlan && !branch)
    return (
      <section aria-label="Plan Flow" className="overflow-auto">
        {emptyPlan}
      </section>
    );

  const members = snapshot?.members ?? [];
  const done = members.filter((ticket) => ticket.status === "Done").length;
  const counted = members.filter(
    (ticket) => !["Canceled", "Duplicate"].includes(ticket.status),
  ).length;
  const needs: FlowLink[] = current
    ? [
        ...current.up,
        ...current.waitsOn
          .filter((blocker) => !blocker.inside_plan)
          .map((blocker) => ({
            reference: blocker.reference,
            title: blocker.title || blocker.reference,
            status: blocker.status,
            group: blocker.status,
            outside: true,
          })),
      ]
    : [];

  return (
    <section
      className="plan-map"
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
      {snapshot && (
        <div className="plan-map-top">
          <strong>
            {done} of {counted} done
          </strong>
          <progress aria-label="Plan completion" value={done} max={counted} />
          <div className="plan-map-counts">
            {groupCounts.map(({ group, count, status }) => (
              <span key={group} data-group={group}>
                <GroupMark group={group} status={status} />
                {`${count} ${group.toLowerCase()}`}
              </span>
            ))}
          </div>
          {branch ? (
            <span className="plan-map-size" aria-live="polite">
              {`${ordered.length} in branch`}
            </span>
          ) : (
            <span className="plan-map-space" />
          )}
          <Button
            variant={branch ? "outline" : "ghost"}
            size="compact"
            aria-pressed={Boolean(branch)}
            disabled={!branch && branchSize === map.items.length}
            onClick={() => {
              const reference = current?.reference ?? null;
              if (branch) changeBranch(undefined, reference);
              else if (reference)
                changeBranch({ origin: reference }, reference);
            }}
          >
            <DesktopIcon name={branch ? "X" : "Focus"} />
            {branch ? "Show all" : "Focus branch"}
          </Button>
          <Popover open={finding} onOpenChange={setFinding}>
            <PopoverTrigger asChild>
              <IconButton
                label="Find in Flow"
                variant="ghost"
                size="icon-sm"
                aria-keyshortcuts="/"
              >
                <DesktopIcon name="Search" />
              </IconButton>
            </PopoverTrigger>
            <PopoverContent
              variant="bar"
              align="end"
              aria-label="Find in Flow"
              onCloseAutoFocus={(event) => {
                // A chosen ticket takes focus itself.
                if (document.activeElement !== document.body)
                  event.preventDefault();
              }}
            >
              <div className="plan-map-list plan-map-search">
                <ChoiceList
                  label="Find in Flow"
                  searchPlaceholder="Find by ID or title…"
                  groups={findGroups}
                  onSelect={(reference) => {
                    setFinding(false);
                    const item = map.byReference.get(reference);
                    if (branch && item && !ordered.includes(item))
                      changeBranch(undefined, reference);
                    else goTo(reference);
                  }}
                />
              </div>
            </PopoverContent>
          </Popover>
        </div>
      )}
      <div
        className="plan-map-scroll q-scroll"
        ref={scrollRef}
        onScroll={(event) => {
          const scroll = event.currentTarget;
          scroll.toggleAttribute("data-scrolled", scroll.scrollTop > 0);
          clipLines();
          if (hasFollowingSlot) {
            const nextTop = scroll.scrollTop;
            setScrollTop((prevTop) => {
              const prevEffective = prevTop ? prevTop + 4 : 0;
              const nextEffective = nextTop ? nextTop + 4 : 0;
              for (const slot of followingSlots) {
                const prevClamped = Math.max(
                  slot.min,
                  Math.min(slot.max, prevEffective),
                );
                const nextClamped = Math.max(
                  slot.min,
                  Math.min(slot.max, nextEffective),
                );
                if (prevClamped !== nextClamped) return nextTop;
              }
              return prevTop;
            });
          }
          if (restored.current) remember(selectedRef.current, branch);
        }}
      >
        <div className="plan-map-grid" ref={gridRef}>
          {flow.columns.map((column, index) => (
            <section
              key={names[index]}
              className="plan-map-well"
              aria-labelledby={`${headingId}-${index}`}
            >
              <div className="plan-map-head">
                <h2>
                  <strong id={`${headingId}-${index}`}>{names[index]}</strong>{" "}
                  <small>{snapshot ? column.length : "…"}</small>
                </h2>
                <span>{captions[index]}</span>
              </div>
              <div className="plan-map-stack" style={{ height: layout.height }}>
                {!snapshot && !failure && (
                  <WaitingGate when={waiting}>
                    <div className="plan-map-placeholder">
                      <Skeleton className="h-full w-full" />
                    </div>
                  </WaitingGate>
                )}
                {column.map((item) => (
                  <FlowCard
                    key={item.reference}
                    item={item}
                    agents={
                      liveAgentsByRef.get(item.reference) ?? EMPTY_AGENTS
                    }
                    selected={current === item}
                    adjacent={adjacent.has(item)}
                    tabStop={current === item}
                    top={topOf(item.reference)}
                    registerCard={registerCard}
                    selectCard={selectCard}
                    onOpen={onOpen}
                    onKeyDown={onCardKeyDown}
                  />
                ))}
                {snapshot && ordered.length > 0 && !column.length && (
                  <p>No tickets here</p>
                )}
              </div>
            </section>
          ))}
          <svg className="plan-map-lines" aria-hidden="true" ref={linesRef}>
            {lines.map((line) => (
              <g
                key={line.key}
                data-edge={line.key}
                data-lit={line.lit || undefined}
              >
                <path d={line.path} />
                <path d={line.head} />
                <circle r="2.1" cx={line.tail[0]} cy={line.tail[1]} />
              </g>
            ))}
          </svg>
          {!snapshot && !failure && (
            <WaitingGate when={waiting}>
              <span role="status" className="sr-only">
                Loading Flow…
              </span>
            </WaitingGate>
          )}
          {!snapshot && failure && (
            <div className="plan-map-notice">
              <FailureState
                failure={failure}
                onRetry={() => void read.retry()}
              />
            </div>
          )}
          {snapshot && !ordered.length && !failure && (
            <div className="plan-map-notice">
              <EmptyState
                title={
                  branch
                    ? "The branch origin is no longer in Flow."
                    : "No open tickets in this Plan"
                }
                description={
                  branch
                    ? "Choose Show all to return to this Plan’s Flow."
                    : "Flow shows the work remaining. Done, Canceled and Duplicate tickets are in List."
                }
              />
            </div>
          )}
        </div>
      </div>
      {current && (
        <footer className="plan-map-foot">
          <Tooltip content={`Show ${current.reference} in Flow`}>
            <button
              type="button"
              aria-label={`Locate ${current.reference}`}
              onClick={() =>
                reveal(current.reference, { center: true, focus: true })
              }
            >
              <DesktopIcon name="LocateFixed" />
              <span>{current.reference}</span>
              <strong>{current.title}</strong>
            </button>
          </Tooltip>
          <div className="plan-map-links" key={current.reference}>
            <FlowLinks
              word="Needs"
              reference={current.reference}
              links={needs}
              onGo={(link) => {
                if (link.outside) onOpen(link.reference, { title: link.title });
                else goTo(link.reference);
              }}
            />
            <FlowLinks
              word="Unlocks"
              reference={current.reference}
              links={current.down}
              onGo={(link) => goTo(link.reference)}
            />
          </div>
          <Button
            variant="default"
            size="compact"
            data-open-ticket
            onClick={() => {
              selectCard(current.reference);
              onOpen(current.reference, { title: current.title });
            }}
          >
            Open ticket <DesktopIcon name="ArrowUpRight" />
          </Button>
        </footer>
      )}
    </section>
  );
}
