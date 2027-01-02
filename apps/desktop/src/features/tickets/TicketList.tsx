import { RecordAgentFace } from "@/features/agents/RecordAgentFace";
import { TicketTypeDisclosure } from "@/features/ticket-types/TicketTypeDisclosure";
import { useTicketTypeDescriptions } from "@/features/ticket-types/use-ticket-type-descriptions";
import { GithubMark } from "@/features/settings/sources/GithubMark";
import { SourceIcon } from "@/features/settings/sources/SourceIcon";
import { useNowSelector } from "@/lib/use-now";
import {
  createContext,
  memo,
  use,
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type CSSProperties,
  type KeyboardEvent,
  type MouseEvent,
  type ReactElement,
  type ReactNode,
} from "react";
import { m, useIsPresent, type MotionStyle } from "motion/react";
import { Spinner } from "@/components/ui/spinner";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import { Item } from "@/components/ui/item";
import { IconButton } from "@/components/ui/icon-button";
import { StatusDot } from "@/components/ui/status-dot";
import { Tooltip } from "@/components/ui/tooltip";
import {
  Appear,
  Arrival,
  CrossfadeText,
  Glide,
  Presence,
} from "@/components/ui/motion";
import {
  arrival,
  departure,
  glide,
  pageArriving,
  rowTokens,
  type RowTokens,
} from "@/components/ui/row-motion";
import {
  isPromoteClick,
  type RecordClickOptions,
} from "@/features/tabs/record-tab-navigation";
import { HiddenContext, read, skip, useRead } from "@/lib/workspace-reads";
import { StatusIcon } from "./StatusIcon";
import { RowTags } from "./RowTags";
import { TicketTagPill } from "./TicketTagPill";
import {
  useTicketTagDisplay,
  type TicketTagDisplay,
} from "./ticket-tag-display";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { useEditingHarness } from "@/features/chats/editing-harness";
import { progressBrief } from "./progress-brief";
import { ago, externalSource, sourceReference } from "./ticket-source";
import {
  useKnownTicket,
  useTicketRecord,
} from "./open-ticket/use-ticket-record";
import { useStickyRows } from "./use-sticky-rows";
import { revealAfterLayout } from "./reveal-after-layout";
import { groupTickets, groupTicketsByType } from "./ticket-groups";
import type { BoardColumnSource } from "./board-columns";
import { statusWord } from "@/lib/statuses";
import {
  progressSummary,
  readiness,
  blockedLabel,
  readinessLabel,
  readyForReview,
  rowContextItem,
  type RowContextKind,
  type RowScope,
} from "./ticket-row";
import { compactAgo, formatDateTime } from "@/lib/format";
import type {
  BrowseTicket,
  Project,
  ProjectField,
  StatusCounts,
} from "@/lib/api/client";
import { sortedValue } from "./field-views";
import { TicketContextTarget } from "./TicketContextTarget";
import type { PlanChoice } from "./ticket-actions-support";
import type { BulkEdit } from "./useBulkEdit";
import "./ticket-list.css";
import { Badge } from "@/components/ui/badge";
import { Count } from "@/components/ui/count";
import { Reference } from "@/components/ui/reference";
import {
  InboxAttentionContext,
  useInboxBadge,
  useTicketReminders,
} from "./use-inbox-attention";
import type { ChatSummary } from "@/features/chats/client";
import {
  useHasSyncStatusProvider,
  useSyncStatus,
} from "@/features/sync/sync-status";
import type { ConflictSummary } from "@/lib/sync-review-api";
import {
  liveTicketAgents,
  type TicketAgent,
} from "@/features/chats/ticket-agents";
import { useTicketAgentDigest } from "@/features/chats/use-ticket-agents";
import { TicketAgentPicker } from "./TicketAgentSignal";
import { linkedTicketSignal } from "./ticket-agent-state";
import { PullRequestAttentionFlag } from "./PullRequestAttentionFlag";
import {
  usePullRequestAttention,
  type PullRequestAttention,
} from "./use-pull-request-attention";

const standaloneConflictsRead = read<null, ConflictSummary[]>({
  key: "sync-conflicts",
  call: async () =>
    (
      await import("@/features/sync-review/conflicts-entry")
    ).syncReview.conflicts(),
  failure: "load the records that need review",
});

/** The rows a cascade moves, and the rest that mounted with them and stay still. */
type Mounted = {
  cascading: ReadonlySet<string>;
  still: ReadonlySet<string>;
};

/** The shortest a row or group heading is, in px. */
const SHORTEST_ROW = 36;

/**
 * The rows that can be on screen as a list mounts, from the window's height:
 * the list starts at its top, and a row below the window is never seen
 * arriving. Rows that are a little out of view only cost a few animations.
 */
function firstScreen(keys: string[]): Mounted {
  const shown = Math.ceil(window.innerHeight / SHORTEST_ROW);
  return {
    cascading: new Set(keys.slice(0, shown)),
    still: new Set(keys.slice(shown)),
  };
}

/** `mounted` without rows no longer listed; during a jump, new keys join `still` without height-0 entry animation. */
function stillHere(
  mounted: Mounted,
  listed: ReadonlySet<string>,
  revealKeys?: readonly string[],
): Mounted {
  const keep = (keys: ReadonlySet<string>) =>
    keys.size === 0 || [...keys].every((key) => listed.has(key))
      ? keys
      : new Set([...keys].filter((key) => listed.has(key)));
  const cascading = keep(mounted.cascading);
  let still = keep(mounted.still);
  if (revealKeys) {
    const added = revealKeys.filter(
      (key) => !cascading.has(key) && !still.has(key),
    );
    if (added.length > 0) {
      still = new Set([...still, ...added]);
    }
  }
  return cascading === mounted.cascading && still === mounted.still
    ? mounted
    : { cascading, still };
}

function hasSharedContext(tickets: BrowseTicket[], scope: RowScope): boolean {
  const first = tickets[0];
  if (!first) return false;
  const { parent, project_id: project } = first;
  if (parent)
    return tickets.every(
      (ticket) =>
        ticket.parent?.reference === parent.reference &&
        ticket.parent.trashed === parent.trashed,
    );
  return Boolean(
    scope.showProject &&
    project &&
    tickets.every((ticket) => !ticket.parent && ticket.project_id === project),
  );
}

/** A row's right-click menu, when the list has one. */
function RowMenu({
  menu,
  ticket,
  open,
  getListed,
  onOpen,
  children,
}: {
  menu: Parameters<typeof TicketList>[0]["menu"];
  ticket: BrowseTicket;
  open: boolean;
  getListed: () => BrowseTicket[];
  onOpen: () => void;
  children: ReactElement;
}) {
  if (!menu) return children;
  return (
    <TicketContextTarget
      ticket={ticket}
      projects={menu.projects}
      plans={menu.plans}
      {...(menu.bulk && { bulk: menu.bulk })}
      getListed={getListed}
      open={open}
      onOpen={onOpen}
    >
      {children}
    </TicketContextTarget>
  );
}

function createRowFocus() {
  let focused: string | undefined;
  let tabStop: string | undefined;
  const listeners = new Map<string, () => void>();

  function moveTabStop(id: string | undefined) {
    if (tabStop === id) return;
    const previous = tabStop;
    tabStop = id;
    if (previous !== undefined) listeners.get(previous)?.();
    if (id !== undefined) listeners.get(id)?.();
  }

  return {
    focus(id: string) {
      focused = id;
      moveTabStop(id);
    },
    reconcile(ordered: BrowseTicket[], selected: string | null) {
      // The last focused row remains the Tab stop while it is listed.
      moveTabStop(
        ordered.find((ticket) => ticket.id === focused)?.id ??
          ordered.find((ticket) => ticket.reference === selected)?.id ??
          ordered[0]?.id,
      );
    },
    isTabStop: (id: string) => tabStop === id,
    subscribe(id: string, notify: () => void) {
      listeners.set(id, notify);
      return () => listeners.delete(id);
    },
  };
}

const EMPTY_AGENTS: readonly TicketAgent[] = [];

type TicketListMenu = Parameters<typeof TicketList>[0]["menu"];

type RowTagsEntry = {
  primary: TicketTagDisplay | undefined;
  lane: readonly TicketTagDisplay[];
  icons: readonly TicketTagDisplay[];
};

const rowTagsCache = new WeakMap<
  (tags: readonly string[]) => TicketTagDisplay[],
  Map<string, RowTagsEntry>
>();

function cachedRowTags(
  tagsFor: (tags: readonly string[]) => TicketTagDisplay[],
  rawTags: readonly string[],
): RowTagsEntry {
  let byKey = rowTagsCache.get(tagsFor);
  if (!byKey) {
    byKey = new Map();
    rowTagsCache.set(tagsFor, byKey);
  }
  const key = rawTags.join("\0");
  let entry = byKey.get(key);
  if (!entry) {
    const tags = tagsFor(rawTags);
    const primary = tags[0]?.primary ? tags[0] : undefined;
    entry = {
      primary,
      lane: primary?.icon ? tags.slice(1) : tags,
      icons: tags.filter((tag) => tag.icon),
    };
    if (byKey.size >= 512) byKey.clear();
    byKey.set(key, entry);
  }
  return entry;
}

type RowHandlers = {
  bindRow: (id: string, node: HTMLButtonElement | null) => void;
  getListed: () => BrowseTicket[];
  open: (reference: string, options?: RecordClickOptions) => void;
  arrivalEnd: (id: string) => void;
  pointerEnter: (id: string) => void;
  pointerLeave: () => void;
  checkboxClick: (
    event: MouseEvent<HTMLInputElement>,
    ticket: BrowseTicket,
  ) => void;
  checkboxChange: (ticket: BrowseTicket) => void;
  rowKeyDown: (
    event: KeyboardEvent<HTMLButtonElement>,
    ticket: BrowseTicket,
  ) => void;
  rowKeyUp: (event: KeyboardEvent<HTMLButtonElement>) => void;
};

type TicketListRowProps = {
  ticket: BrowseTicket;
  focus: ReturnType<typeof createRowFocus>;
  handlers: RowHandlers;
  isSelected: boolean;
  checked: boolean;
  selectable: boolean;
  selectionDisabled: boolean;
  grouped: boolean;
  typeInHeader: boolean;
  typeDescription: string | undefined;
  headerSaysWord: boolean;
  unreadUpdate: boolean;
  scope: RowScope;
  hideContext: boolean;
  simple: boolean;
  navigator: boolean;
  trashView: boolean;
  needsReview: boolean;
  agents: readonly TicketAgent[];
  workWarning: string | null;
  chat: ChatSummary | undefined;
  reminderDue: boolean;
  prAttention: PullRequestAttention | undefined;
  tags: RowTagsEntry | undefined;
  menu: TicketListMenu;
  rowAction: ((ticket: BrowseTicket) => ReactNode) | undefined;
  arriving: boolean;
  order: string;
  cascades: boolean;
  cascadeIndex: number;
  still: boolean;
  hidden: boolean;
  tokens: RowTokens;
};

function sameRowTokens(a: RowTokens, b: RowTokens): boolean {
  return (
    a === b ||
    (a.rise === b.rise &&
      a.blurIn === b.blurIn &&
      a.blurOut === b.blurOut &&
      a.enter.duration === b.enter.duration &&
      a.exit.duration === b.exit.duration &&
      a.springs.glide.duration === b.springs.glide.duration &&
      a.springs.smooth.duration === b.springs.smooth.duration &&
      a.springs.travel.duration === b.springs.travel.duration)
  );
}

function sameAgents(
  a: readonly TicketAgent[],
  b: readonly TicketAgent[],
): boolean {
  return (
    a === b ||
    (a.length === b.length && a.every((item, index) => item === b[index]))
  );
}

function sameMenu(
  a: TicketListMenu,
  b: TicketListMenu,
  wasChecked: boolean,
  isChecked: boolean,
): boolean {
  if (a === b) return true;
  if (!a || !b) return false;
  if (a.projects !== b.projects || a.plans !== b.plans) return false;
  if (Boolean(a.bulk) !== Boolean(b.bulk)) return false;
  if (!a.bulk || !b.bulk) return true;
  // Unchecked rows never open BulkActions; checked rows follow the selection's state.
  if (!wasChecked && !isChecked) return true;
  return (
    a.bulk.selection === b.bulk.selection &&
    a.bulk.pending === b.bulk.pending &&
    a.bulk.failure === b.bulk.failure &&
    a.bulk.notice === b.bulk.notice
  );
}

function sameTicketRow(
  before: TicketListRowProps,
  after: TicketListRowProps,
): boolean {
  const {
    scope: scopeA,
    menu: menuA,
    agents: agentsA,
    tokens: tokensA,
    ...restA
  } = before;
  const {
    scope: scopeB,
    menu: menuB,
    agents: agentsB,
    tokens: tokensB,
    ...restB
  } = after;
  return (
    scopeA.showPlan === scopeB.showPlan &&
    scopeA.showProject === scopeB.showProject &&
    scopeA.plans === scopeB.plans &&
    scopeA.projects === scopeB.projects &&
    sameMenu(menuA, menuB, before.checked, after.checked) &&
    sameAgents(agentsA, agentsB) &&
    sameRowTokens(tokensA, tokensB) &&
    (Object.keys(restA) as (keyof typeof restA)[]).every(
      (key) => restA[key] === restB[key],
    )
  );
}

/**
 * One row of the list, including its roving Tab stop subscription. Memoized so
 * moving selection with arrow keys or clicks redraws only the rows that changed.
 */
const TicketListRow = memo(function TicketListRow({
  ticket,
  focus,
  handlers,
  isSelected,
  checked,
  selectable,
  selectionDisabled,
  grouped,
  typeInHeader,
  typeDescription,
  headerSaysWord,
  unreadUpdate,
  scope,
  hideContext,
  simple,
  navigator,
  trashView,
  needsReview,
  agents,
  workWarning,
  chat,
  reminderDue,
  prAttention,
  tags,
  menu,
  rowAction,
  arriving,
  order,
  cascades,
  cascadeIndex,
  still,
  hidden,
  tokens,
}: TicketListRowProps) {
  const present = useIsPresent();
  const subscribe = useCallback(
    (notify: () => void) => focus.subscribe(ticket.id, notify),
    [focus, ticket.id],
  );
  const tabStop = useSyncExternalStore(subscribe, () =>
    focus.isTabStop(ticket.id),
  );
  const keyboard = present && tabStop;
  const onFocusCapture = () => {
    if (present) focus.focus(ticket.id);
  };
  const primaryTag = tags?.primary;
  const compactType = typeInHeader ? undefined : ticket.ticket_type;
  // A legacy primary tag also uses the status lane. With a ticket type there,
  // let the tag join the other tags.
  const laneTags =
    !navigator && compactType && primaryTag?.icon
      ? [primaryTag, ...(tags?.lane ?? [])]
      : tags?.lane;
  const hasAgentSignal = agents.length > 0;
  const warningId = `ticket-work-warning-${ticket.id}`;
  const descriptionId = `ticket-pr-attention-${ticket.id}`;
  const details = {
    ticket,
    scope,
    hideContext,
    simple,
    navigator,
    trashView,
    needsReview,
    hasAgentSignal,
    chat,
    prAttention,
    reminderDue,
  };
  const action = useMemo(() => rowAction?.(ticket), [rowAction, ticket]);
  // A row released from its hold travels to its new group. Memoized so an
  // exiting row or a focus-only Tab-stop update does not re-measure layout.
  const motion = useMemo(
    () => ({
      ...glide(order, arriving ? "travel" : "smooth", tokens),
      ...arrival(cascadeIndex, { space: !cascades }, tokens),
      // What leaves while the list is hidden is gone when it is back.
      ...(!hidden && departure({ space: true }, tokens)),
      // Below the first screen of a cascade: there, not arriving.
      ...(still && { initial: false as const }),
    }),
    [order, arriving, tokens, cascadeIndex, cascades, hidden, still],
  );
  const workPicker = hasAgentSignal && (
    <TicketAgentPicker
      agents={agents}
      reference={ticket.reference}
      keyboard={keyboard}
      warning={workWarning}
    />
  );
  const openTicket = useCallback(
    () => handlers.open(ticket.reference),
    [handlers, ticket.reference],
  );
  return (
    <Item variant={navigator ? "navigator" : "ledger"} asChild>
      <m.li
        {...motion}
        data-arrive="row"
        {...(hasAgentSignal &&
          !navigator && {
            style: {
              "--ticket-agent-count": agents.length,
            } as MotionStyle,
          })}
        data-primary-tag={(!!primaryTag && !primaryTag.icon) || undefined}
        data-arrival-fill={arriving || undefined}
        onAnimationEnd={(event) => {
          if (
            event.target instanceof HTMLElement &&
            event.target.dataset.slot === "arrival"
          )
            handlers.arrivalEnd(ticket.id);
        }}
        onFocusCapture={onFocusCapture}
        onPointerEnter={() => handlers.pointerEnter(ticket.id)}
        onPointerLeave={handlers.pointerLeave}
      >
        {!selectable && (
          // Keeps rows aligned with lists that have a selection column.
          <span className="ticket-select" aria-hidden="true" />
        )}
        {selectable && (
          <label className="ticket-select">
            <input
              type="checkbox"
              tabIndex={-1}
              aria-label={`Select ${ticket.reference}`}
              checked={checked}
              disabled={selectionDisabled}
              onClick={(event) => handlers.checkboxClick(event, ticket)}
              onChange={() => handlers.checkboxChange(ticket)}
            />
          </label>
        )}
        <RowMenu
          menu={menu}
          ticket={ticket}
          open={isSelected}
          getListed={handlers.getListed}
          onOpen={openTicket}
        >
          <button
            ref={(node) => handlers.bindRow(ticket.id, node)}
            type="button"
            className="ticket-row"
            data-ticket-reference={ticket.reference}
            data-rows={simple ? "simple" : "detailed"}
            data-status={ticket.status}
            aria-pressed={isSelected}
            aria-describedby={
              prAttention
                ? descriptionId
                : navigator
                  ? `ticket-caption-${ticket.id}`
                  : hasAgentSignal && workWarning
                    ? warningId
                    : undefined
            }
            tabIndex={keyboard ? 0 : -1}
            onClick={(event) => {
              if (event.detail <= 1) {
                if (isPromoteClick(event)) {
                  handlers.open(ticket.reference, {
                    promote: true,
                    title: ticket.title,
                  });
                } else {
                  handlers.open(ticket.reference);
                }
              }
            }}
            onFocus={(event) => {
              event.currentTarget.scrollIntoView?.({
                block: "nearest",
              });
            }}
            onKeyDown={(event) => handlers.rowKeyDown(event, ticket)}
            onKeyUp={handlers.rowKeyUp}
            aria-keyshortcuts={
              selectable
                ? "Space Enter Shift+ArrowDown Shift+ArrowUp Meta+A Control+A"
                : undefined
            }
          >
            <RowFace
              {...details}
              grouped={grouped}
              headerSaysWord={headerSaysWord}
              unreadUpdate={unreadUpdate}
            />
            {prAttention && (
              <span hidden id={descriptionId}>
                {prAttention.description}
              </span>
            )}
          </button>
        </RowMenu>
        {compactType && (
          <span className="ticket-list-type">
            <TicketTypeDisclosure
              type={compactType}
              description={typeDescription}
              glyphSize={15}
              keyboard={keyboard}
            />
          </span>
        )}
        {navigator && (
          <RowDetails
            {...details}
            workPicker={workPicker}
            primaryTag={primaryTag}
            icons={tags?.icons}
            keyboard={keyboard}
          />
        )}
        {!navigator && hasAgentSignal && (
          <span
            className="ticket-row-work"
            data-warning={workWarning ? "" : undefined}
          >
            {workPicker}
            {workWarning && (
              <span className="ticket-row-work-warning" id={warningId}>
                <StatusDot tone="attention" size={6} />
                <span className="ticket-row-work-warning-label">
                  {workWarning}
                </span>
              </span>
            )}
          </span>
        )}
        {!navigator && !compactType && primaryTag?.icon && (
          <span className="ticket-list-primary-icon ticket-primary-icon">
            <Reference aria-hidden data-tag-reference="" />
            <TicketTagPill
              tag={primaryTag}
              iconSurface="list"
              disclosure="focus"
              keyboard={keyboard}
            />
          </span>
        )}
        {!navigator && !!laneTags?.length && (
          <span className="ticket-row-tags-lane">
            <RowTags tags={laneTags} ledger keyboard={keyboard} />
          </span>
        )}
        {rowAction && <span className="ticket-row-action">{action}</span>}
        {isSelected && (
          // The open ticket's highlight glides between rows.
          <Glide id="ticket-list-open" />
        )}
        {arriving && <Arrival at={1} />}
      </m.li>
    </Item>
  );
}, sameTicketRow);

export function TicketList({
  tickets,
  selected,
  navigator = selected !== null,
  onOpen,
  bulkSelection,
  onToggle,
  onSelectMany,
  menu,
  selectable,
  selectionDisabled = false,
  scope,
  hideSharedContext = false,
  rowAction,
  grouping,
  typeGrouping,
  singleStatus = false,
  trashView = false,
  simple = true,
  sortedBy,
  empty,
  scopeKey = "",
  cascade: cascadeRequested = false,
  onCascaded,
  visible = true,
  reveal = null,
  onRevealed,
}: {
  tickets: BrowseTicket[];
  empty?: ReactNode;
  scopeKey?: string;
  /**
   * The rows present when the list mounts fade up top first, as when it
   * replaces the board or the placeholders. Only the rows in view take part, so
   * a long list never starts hundreds of animations. A page arrival in progress
   * does it instead.
   */
  cascade?: boolean;
  /** Called once the list has mounted with `cascade`, which is one-shot. */
  onCascaded?: () => void;
  /** False while another pane covers or hides the list (e.g. narrow detail). */
  visible?: boolean;
  /** A ticket to scroll into view once its row is listed, as a jump asks. */
  reveal?: string | null;
  onRevealed?: () => void;
  selected: string | null;
  /** Use the compact navigator when this List shares the screen with its reader. */
  navigator?: boolean;
  onOpen: (reference: string, options?: RecordClickOptions) => void;
  bulkSelection: string[];
  onToggle: (reference: string) => void;
  /**
   * Adds several tickets to the selection: a Shift-click or Shift+↑/↓ range
   * from the last one toggled, or Mod+A for every listed ticket.
   */
  onSelectMany?: (references: string[]) => void;
  /**
   * Gives each row its right-click menu. `bulk` is the list's bulk edit: with
   * two or more rows checked, a checked row opens the bulk menu.
   */
  menu?: {
    projects: Project[];
    plans: PlanChoice[];
    bulk?: BulkEdit;
  };
  selectable: boolean;
  selectionDisabled?: boolean;
  scope: RowScope;
  /** In a Plan, omit a parent or project label shared by every displayed row. */
  hideSharedContext?: boolean;
  /** An optional control after each row, revealed on hover and keyboard focus. */
  rowAction?: (ticket: BrowseTicket) => ReactNode;
  /**
   * Group the rows by status, with the counts of the whole result and an Add
   * action per group. Without it the list is flat and each row names its status.
   */
  typeGrouping?: {
    counts: NonNullable<StatusCounts["ticket_types"]>;
    onAdd?: (type: string | null, trigger: HTMLButtonElement) => void;
  };
  grouping?: {
    counts: StatusCounts;
    /** One Project's statuses, when the list is of that Project. */
    source?: BoardColumnSource;
    /** A Plan List can fold its Done group. */
    done?: { open: boolean; onOpenChange: (open: boolean) => void };
    /** Omit to hide the per-group Add action (a read-only scope). */
    onAdd?: (status: string, trigger: HTMLButtonElement) => void;
    /** A new ticket could not start at these steps; Duplicate still acts. */
    noNewTickets?: boolean;
  };
  /**
   * The view lists one status (Ready, In progress, or a status filter): no
   * group header and no per-row status word, since the view's title says it.
   * A Todo row still carries Ready or Blocked.
   */
  singleStatus?: boolean;
  /** Every row is Ready (the Ready view), so the per-row Ready dot is omitted. */
  readyView?: boolean;
  /** Every row is trashed (the Trash view), so the ledger's time omits "Trashed". */
  trashView?: boolean;
  /** Simple rows: one line, ending with the Ready or Blocked dot and the time. */
  simple?: boolean;
  /** The field the list is sorted by: its value ends each row, in place of the age. */
  sortedBy?: ProjectField | undefined;
}) {
  const reminders = useTicketReminders();
  const hasReminders = (reminders?.size ?? 0) > 0;
  const reminderNow = useNowSelector((now) => (hasReminders ? now : 0));
  const bulkSelectionSet = useMemo(
    () => new Set(bulkSelection),
    [bulkSelection],
  );
  const badge = useInboxBadge();
  const unreadUpdates = useMemo(
    () =>
      new Set(
        badge?.entries
          .filter(
            (entry) =>
              entry.kind === "activity" && !entry.read && !entry.deleted,
          )
          .map((entry) => entry.reference),
      ),
    [badge?.entries],
  );
  const digest = useTicketAgentDigest();
  // Read the full attention context only when no host digest is supplied.
  const fallbackChats =
    digest === null ? (use(InboxAttentionContext)?.chats ?? null) : null;
  const ticketChats = useMemo(() => {
    const map = new Map<string, ChatSummary>();
    if (!fallbackChats?.length) return map;
    for (const chat of fallbackChats) {
      const signal = linkedTicketSignal(chat);
      if (!signal) continue;
      for (const { reference } of chat.tickets) {
        const previous = linkedTicketSignal(map.get(reference));
        if (!previous || previous === "working" || signal === "approval")
          map.set(reference, chat);
      }
    }
    return map;
  }, [fallbackChats]);
  const known = useKnownTicket();
  const sticky = useStickyRows(
    tickets,
    selected,
    known,
    bulkSelection,
    scopeKey,
  );
  const typeDescriptions = useTicketTypeDescriptions(
    visible && sticky.tickets.some(({ ticket_type }) => !!ticket_type),
  );
  const pullRequestAttention = usePullRequestAttention(sticky.tickets);
  // A held row shows the newest copy known of its Ticket. Only the open
  // Ticket's row that the list dropped follows its read; no other row, and the
  // list otherwise, re-renders for a Ticket's read.
  useTicketRecord(sticky.watching);
  const { tagsFor, primaryHasIcons } = useTicketTagDisplay(
    sticky.tickets.length > 0,
  );
  const rowTags = useMemo(() => {
    const map = new Map<string, RowTagsEntry>();
    for (const ticket of sticky.tickets) {
      if (ticket.tags.length)
        map.set(ticket.id, cachedRowTags(tagsFor, ticket.tags));
    }
    return map;
  }, [sticky.tickets, tagsFor]);
  const indexedScope = useMemo<RowScope>(
    () => ({
      ...scope,
      planById: new Map(scope.plans.map((item) => [item.id, item.name])),
      projectById: new Map(scope.projects.map((item) => [item.id, item.name])),
    }),
    [scope],
  );
  // Sizes the reference column to the longest reference on screen (#289),
  // counting the rows held after the list dropped them.
  let referenceChars = 0;
  for (const { reference } of sticky.tickets)
    referenceChars = Math.max(referenceChars, reference.length);
  // And the time column to the longest time: "2h", "25 Nov", "25 thg 11, 2025".
  const timeChars = useNowSelector((now) => {
    let longest = 0;
    for (const ticket of sticky.tickets)
      longest = Math.max(
        longest,
        timeWidth(visibleAge(ticket, now, navigator, trashView, sortedBy)),
      );
    return longest;
  });
  const hasSyncProvider = useHasSyncStatusProvider();
  const { status: syncStatus } = useSyncStatus();
  const standaloneConflicts = useRead(
    standaloneConflictsRead,
    hasSyncProvider ? skip : null,
  );
  const conflictItems = hasSyncProvider
    ? syncStatus?.needs_review
    : standaloneConflicts.value;
  const needsReview = useMemo(
    () =>
      new Set(
        (conflictItems ?? [])
          .filter((item) => item.kind === "ticket")
          .map((item) => item.id),
      ),
    [conflictItems],
  );
  const rows = useRef(new Map<string, HTMLButtonElement>());
  const [rowFocus] = useState(createRowFocus);
  // Groups and rows share one list so a row that changes group keeps its
  // element and the list keeps its scroll position.
  const groupingCounts = grouping?.counts;
  const typeCounts = typeGrouping?.counts;
  const groupingSource = grouping?.source;
  const groupingDoneOpen = grouping?.done?.open;
  const entries = useMemo<
    (
      | {
          header: ReturnType<
            typeof groupTickets | typeof groupTicketsByType
          >[number];
        }
      | { ticket: BrowseTicket }
    )[]
  >(
    () =>
      typeCounts
        ? groupTicketsByType(sticky.tickets, typeCounts, sticky.placed).flatMap(
            (group) => [
              { header: group },
              ...group.tickets.map((ticket) => ({ ticket })),
            ],
          )
        : groupingCounts && !singleStatus
          ? groupTickets(
              sticky.tickets,
              groupingCounts,
              sticky.placed,
              groupingSource,
            ).flatMap((group) => [
              { header: group },
              ...(group.kind === "Done" && groupingDoneOpen === false
                ? []
                : group.tickets.map((ticket) => ({ ticket }))),
            ])
          : sticky.tickets.map((ticket) => ({ ticket })),
    [
      typeCounts,
      groupingCounts,
      groupingSource,
      groupingDoneOpen,
      singleStatus,
      sticky.tickets,
      sticky.placed,
    ],
  );
  const ordered = useMemo(
    () => entries.flatMap((entry) => ("ticket" in entry ? [entry.ticket] : [])),
    [entries],
  );
  const hideContext =
    hideSharedContext && hasSharedContext(ordered, indexedScope);
  useLayoutEffect(
    () => rowFocus.reconcile(ordered, selected),
    [rowFocus, ordered, selected],
  );
  // Where a Shift range starts: the ticket last toggled by itself.
  const anchor = useRef<string | null>(null);
  // A Shift-click already applied its range; its change event must not toggle.
  const ranged = useRef(false);
  const canSelect = selectable && !selectionDisabled;
  const latest = useRef({
    ordered,
    selected,
    selectable,
    selectionDisabled,
    canSelect,
    onOpen,
    onToggle,
    onSelectMany,
    sticky,
  });
  useLayoutEffect(() => {
    latest.current = {
      ordered,
      selected,
      selectable,
      selectionDisabled,
      canSelect,
      onOpen,
      onToggle,
      onSelectMany,
      sticky,
    };
  });
  const [rowHandlers] = useState<RowHandlers>(() => {
    const focusTicket = (ticket: BrowseTicket | undefined) => {
      if (ticket) rows.current.get(ticket.id)?.focus();
    };
    const rangeTo = (to: BrowseTicket) => {
      const items = latest.current.ordered;
      const from = items.findIndex((item) => item.reference === anchor.current);
      const end = items.findIndex((item) => item.id === to.id);
      if (from < 0 || end < 0) return [to.reference];
      const [low, high] = from < end ? [from, end] : [end, from];
      return items.slice(low, high + 1).map((item) => item.reference);
    };
    return {
      bindRow(id, node) {
        if (node) rows.current.set(id, node);
        else rows.current.delete(id);
      },
      getListed() {
        return latest.current.sticky.tickets;
      },
      open(reference, options) {
        latest.current.onOpen(reference, options);
      },
      arrivalEnd(id) {
        latest.current.sticky.onArrivalEnd(id);
      },
      pointerEnter(id) {
        latest.current.sticky.onPointerEnter(id);
      },
      pointerLeave() {
        latest.current.sticky.onPointerLeave();
      },
      checkboxClick(event, ticket) {
        // Shift-click selects the range from the last ticket toggled.
        if (event.shiftKey && anchor.current && latest.current.onSelectMany) {
          event.preventDefault();
          ranged.current = true;
          window.setTimeout(() => (ranged.current = false), 0);
          latest.current.onSelectMany(rangeTo(ticket));
        }
      },
      checkboxChange(ticket) {
        if (ranged.current) {
          ranged.current = false;
          return;
        }
        anchor.current = ticket.reference;
        latest.current.onToggle(ticket.reference);
      },
      rowKeyDown(event, ticket) {
        const {
          ordered: items,
          selected: currentSelected,
          selectable: isSelectable,
          selectionDisabled: isSelectionDisabled,
          canSelect: allowSelect,
          onOpen: openRow,
          onToggle: toggleRow,
          onSelectMany: selectMany,
        } = latest.current;
        const index = items.findIndex((item) => item.id === ticket.id);
        const plain = !event.metaKey && !event.ctrlKey && !event.altKey;
        if (
          allowSelect &&
          selectMany &&
          event.shiftKey &&
          (event.key === "ArrowDown" || event.key === "ArrowUp")
        ) {
          // Shift+↑/↓ extends the selection as focus moves.
          event.preventDefault();
          const next = items[index + (event.key === "ArrowDown" ? 1 : -1)];
          if (!next) return;
          anchor.current ??= ticket.reference;
          selectMany(rangeTo(next));
          focusTicket(next);
        } else if (
          allowSelect &&
          selectMany &&
          (event.metaKey || event.ctrlKey) &&
          !event.altKey &&
          event.key.toLowerCase() === "a"
        ) {
          // Mod+A selects every listed ticket.
          event.preventDefault();
          selectMany(items.map((item) => item.reference));
        } else if (
          event.key === "ArrowDown" ||
          event.key === "ArrowUp" ||
          (plain && (event.key === "j" || event.key === "k"))
        ) {
          event.preventDefault();
          const down = event.key === "ArrowDown" || event.key === "j";
          const next = items[index + (down ? 1 : -1)];
          focusTicket(next);
          if (currentSelected && next) openRow(next.reference);
        } else if (event.key === "Home" || event.key === "End") {
          event.preventDefault();
          focusTicket(event.key === "Home" ? items[0] : items.at(-1));
        } else if (event.key === "Enter") {
          event.preventDefault();
          openRow(ticket.reference);
        } else if (event.key === " " && isSelectable && !isSelectionDisabled) {
          // Space selects for bulk actions; Enter opens.
          event.preventDefault();
          anchor.current = ticket.reference;
          toggleRow(ticket.reference);
        }
      },
      rowKeyUp(event) {
        // Stop the native Space-click that would open the ticket.
        if (
          event.key === " " &&
          latest.current.selectable &&
          !latest.current.selectionDisabled
        )
          event.preventDefault();
      },
    };
  });
  const keyOf = (entry: (typeof entries)[number]) =>
    "header" in entry ? `group-${entry.header.status}` : entry.ticket.id;
  // Rows are measured for a glide only when the order changes, not on every
  // hover or focus.
  const keys = entries.map(keyOf);
  const order = keys.join();
  // The cascade is one-shot: only the rows in view when the list mounts take
  // part, and they fade up in place with no height. The rest of what mounted is
  // simply there. A row added later opens its own space, and so does one that
  // left and came back, so a row's place in either set ends when it leaves.
  const [mounted, setMounted] = useState<Mounted>(() =>
    cascadeRequested && !pageArriving()
      ? firstScreen(keys)
      : { cascading: new Set(), still: new Set() },
  );
  const kept = stillHere(mounted, new Set(keys), reveal ? keys : undefined);
  if (kept !== mounted) setMounted(kept);
  // A list that is shown again after being hidden (the First-run guide giving
  // way, a page coming back) arrives with its page: the shell cascades it. What
  // mounts in that same commit is simply there, so a row has one owner for its
  // arrival and its rise does not play twice. (`wasHidden` lags the reveal by a
  // frame, which is what makes it visible in the commit that shows the list.)
  const hidden = useContext(HiddenContext);
  const [wasHidden, setWasHidden] = useState(hidden);
  useEffect(() => {
    const frame = requestAnimationFrame(() => setWasHidden(hidden));
    return () => cancelAnimationFrame(frame);
  }, [hidden]);
  const revealed = wasHidden && !hidden;
  useEffect(() => {
    if (cascadeRequested) onCascaded?.();
  }, [cascadeRequested, onCascaded]);
  const revealTicketId = reveal
    ? (sticky.tickets.find((item) => item.reference === reveal)?.id ?? null)
    : null;
  // A jump confirms post-layout row visibility (accounting for sticky headers
  // and deferred layout sizing) and yields immediately if the user scrolls.
  useEffect(() => {
    if (!visible || !reveal || !revealTicketId) return;
    const row = rows.current.get(revealTicketId);
    if (!row) return;
    return revealAfterLayout({
      target: row,
      scrollers: [row.closest<HTMLElement>(".ticket-scroll")],
      onDone: () => onRevealed?.(),
      onCancel: () => onRevealed?.(),
    });
  }, [visible, reveal, revealTicketId, onRevealed]);
  // The motion tokens, once for every row of this render.
  const tokens = rowTokens();
  return (
    <SortedBy.Provider value={sortedBy}>
      {/* Once the last rows are leaving, the list's own padding closes with them. */}
      <ul
        className="ticket-rows"
        data-grouped={
          Boolean(typeGrouping || (grouping && !singleStatus)) || undefined
        }
        data-empty={entries.length === 0 || undefined}
        data-primary-artwork={primaryHasIcons || undefined}
        data-trash={trashView || undefined}
        style={
          {
            "--reference-chars": referenceChars,
            // A long field value is cut short rather than taking the title's room.
            "--time-chars": Math.min(timeChars, 16),
          } as CSSProperties
        }
      >
        <Presence
          initial={mounted.cascading.size > 0}
          presenceAffectsLayout={false}
        >
          {entries.map((entry, position) => {
            const key = keys[position]!;
            const cascades = mounted.cascading.has(key);
            if ("header" in entry) {
              const shape = { space: !cascades, gap: position === 0 ? 0 : 6 };
              const headerMotion = {
                ...glide(order, "smooth", tokens),
                ...arrival(cascades ? position : 0, shape, tokens),
                // What leaves while the list is hidden is gone when it is back.
                ...(!hidden &&
                  departure({ space: true, gap: shape.gap }, tokens)),
                // Below the first screen of a cascade: there, not arriving.
                ...((revealed || mounted.still.has(key)) && {
                  initial: false as const,
                }),
              };
              const {
                status,
                kind,
                name,
                color,
                count,
                tickets: shown,
              } = entry.header;
              const groupType =
                "type" in entry.header ? entry.header.type : undefined;
              const done = kind === "Done" ? grouping?.done : undefined;
              const fallback = grouping?.source?.columns.some(
                (column) => column.id === status && column.unmapped,
              );
              // Ready is summarised here, not repeated on every row (list R-10);
              // only a whole group can say how many are ready.
              const ready =
                kind === "Todo" && shown.length === count
                  ? shown.filter((ticket) => readiness(ticket).kind === "ready")
                      .length
                  : 0;
              return (
                <Item key={`group-${status}`} variant="ledger-group" asChild>
                  <m.li
                    className="ticket-group-header"
                    data-status={kind}
                    // The gap above a group opens and closes with its header.
                    {...headerMotion}
                  >
                    {done ? (
                      <h2>
                        <Button
                          type="button"
                          variant="ghost"
                          size="xs"
                          className="-ml-2"
                          aria-label={`${name} ${count} ${count === 1 ? "ticket" : "tickets"}`}
                          aria-expanded={done.open}
                          onClick={() => done.onOpenChange(!done.open)}
                        >
                          <DesktopIcon
                            name="ChevronRight"
                            size="inherit"
                            data-icon="inline-start"
                            {...(done.open && { className: "rotate-90" })}
                          />
                          {name}
                          <Count>{count}</Count>
                        </Button>
                      </h2>
                    ) : (
                      <>
                        {kind ? (
                          <StatusIcon status={kind} color={color} decorative />
                        ) : groupType ? (
                          <TicketTypeDisclosure
                            type={groupType}
                            description={typeDescriptions.get(groupType.id)}
                            glyphSize={15}
                          />
                        ) : (
                          <DesktopIcon name="CircleDashed" size={14} />
                        )}
                        <h2>{name}</h2>
                        {/* Always the group's total, never the part shown (list R-09). */}
                        {/* The noun sits outside Count so the number alone crossfades. */}
                        <Count>{count}</Count>
                        <span className="sr-only">
                          {" "}
                          {count === 1 ? "ticket" : "tickets"}
                        </span>
                      </>
                    )}
                    {kind === "Todo" && shown.length === count && (
                      <span className="ticket-group-meta">
                        <CrossfadeText>{`· ${ready} ready`}</CrossfadeText>
                      </span>
                    )}
                    {typeGrouping?.onAdd && groupType !== undefined && (
                      <span className="ticket-group-add">
                        <IconButton
                          label={
                            groupType
                              ? `Add ${name} ticket`
                              : "Add ticket without a type"
                          }
                          data-project-add=""
                          onClick={(event) =>
                            typeGrouping.onAdd?.(
                              groupType?.id ?? null,
                              event.currentTarget,
                            )
                          }
                        >
                          <DesktopIcon name="Plus" />
                        </IconButton>
                      </span>
                    )}
                    {grouping?.onAdd &&
                      !fallback &&
                      (!grouping.noNewTickets || status === "Duplicate") &&
                      !grouping.source?.columns.some(
                        (column) => column.id === status && column.waiting,
                      ) && (
                        // Revealed on header hover or focus; it stays in the tab order.
                        <span className="ticket-group-add">
                          <IconButton
                            // The Duplicate group's action names what it opens (R-03).
                            label={
                              status === "Duplicate"
                                ? "Mark a ticket as duplicate…"
                                : `Add ${name} ticket`
                            }
                            data-project-add=""
                            onClick={(event) =>
                              grouping.onAdd?.(status, event.currentTarget)
                            }
                          >
                            <DesktopIcon name="Plus" />
                          </IconButton>
                        </span>
                      )}
                  </m.li>
                </Item>
              );
            }
            const { ticket } = entry;
            const arriving = sticky.arrivals.has(ticket.id);
            const tags = rowTags.get(ticket.id);
            const rawAgents = ticket.trashed
              ? undefined
              : digest?.get(ticket.id);
            const agents = rawAgents?.length
              ? liveTicketAgents(rawAgents)
              : EMPTY_AGENTS;
            const hasAgentSignal = agents.length > 0;
            const needsSyncReview = needsReview.has(ticket.id);
            const workWarning = needsSyncReview
              ? "Needs review"
              : externalSource(ticket)?.unavailable
                ? "Source unavailable"
                : null;
            const chat = ticketChats.get(ticket.reference);
            const projectedAttention = pullRequestAttention.get(
              ticket.reference,
            );
            const prAttention =
              projectedAttention &&
              !needsSyncReview &&
              !hasAgentSignal &&
              !chat &&
              !externalSource(ticket)?.unavailable
                ? projectedAttention
                : undefined;
            return (
              <TicketListRow
                key={ticket.id}
                ticket={ticket}
                focus={rowFocus}
                handlers={rowHandlers}
                isSelected={ticket.reference === selected}
                checked={bulkSelectionSet.has(ticket.reference)}
                selectable={selectable}
                selectionDisabled={selectionDisabled}
                grouped={Boolean(grouping && !singleStatus)}
                typeInHeader={Boolean(typeGrouping)}
                typeDescription={
                  !typeGrouping && ticket.ticket_type
                    ? typeDescriptions.get(ticket.ticket_type.id)
                    : undefined
                }
                headerSaysWord={Boolean(
                  grouping?.source?.defaultColumn &&
                  !singleStatus &&
                  grouping.source.columnOf(ticket) ===
                    ticket.project_status?.id,
                )}
                unreadUpdate={
                  !ticket.trashed && unreadUpdates.has(ticket.reference)
                }
                scope={indexedScope}
                hideContext={hideContext}
                simple={simple}
                navigator={navigator}
                trashView={trashView}
                needsReview={needsSyncReview}
                agents={agents}
                workWarning={workWarning}
                chat={chat}
                reminderDue={(() => {
                  const dueAt = reminders?.get(ticket.reference);
                  return Boolean(dueAt && Date.parse(dueAt) <= reminderNow);
                })()}
                prAttention={prAttention}
                tags={tags}
                menu={menu}
                rowAction={rowAction}
                arriving={arriving}
                order={order}
                cascades={cascades}
                cascadeIndex={cascades ? position : 0}
                still={revealed || mounted.still.has(key)}
                hidden={hidden}
                tokens={tokens}
              />
            );
          })}
        </Presence>
      </ul>
      <Presence initial={false}>
        {/* Nobody sees it while the list is hidden, and it must not be left to fade out over the page that replaces the list. */}
        {!hidden && sticky.tickets.length === 0 && empty && (
          <Appear key="empty" rise="overlay">
            {empty}
          </Appear>
        )}
      </Presence>
    </SortedBy.Provider>
  );
}

function sourceRowButton(anchor: HTMLElement) {
  return anchor.closest("button");
}

/** The owner of an externally owned ticket; a local ticket has no pill. */
export function SourcePill({
  ticket,
  showOnRowFocus = false,
}: {
  ticket: BrowseTicket;
  showOnRowFocus?: boolean;
}) {
  const source = externalSource(ticket);
  if (!source) return null;
  const isGithub = source.provider === "github";
  const label = isGithub ? source.number : sourceReference(source).label;
  return (
    <Tooltip
      content={`Owned by ${source.provider_name}: ${source.display}`}
      {...(isGithub && showOnRowFocus ? { focusTarget: sourceRowButton } : {})}
    >
      <Badge
        variant="source"
        size={isGithub ? "sm" : "default"}
        // Raised: the pill keeps its fill when the row is hovered or selected.
        tone="raised"
      >
        <span className="sr-only">
          Owned by {source.provider_name}, {isGithub ? source.display : label}
        </span>
        {isGithub ? (
          <GithubMark />
        ) : source.provider_icon_svg ? (
          <SourceIcon svg={source.provider_icon_svg} size={14} />
        ) : (
          <DesktopIcon name="Cloud" size="inherit" />
        )}
        {label && <span aria-hidden="true">{label}</span>}
      </Badge>
    </Tooltip>
  );
}

function ContextIcon({ kind }: { kind: RowContextKind | "unlinked" }) {
  // The Duplicate status glyph, never a copy icon (list R-06).
  if (kind === "duplicate")
    return <StatusIcon status="Duplicate" size={12} decorative />;
  if (kind === "subticket")
    return <DesktopIcon name="CornerDownRight" size={14} />;
  if (kind === "plan") return <DesktopIcon name="Layers" size={14} />;
  return <DesktopIcon name="Folder" size={14} />;
}

type RowFaceProps = {
  ticket: BrowseTicket;
  /** The group header names the status, so the row's glyph has no tooltip. */
  grouped: boolean;
  /** The group header already names the ticket's own status. */
  headerSaysWord: boolean;
  unreadUpdate: boolean;
  scope: RowScope;
  hideContext: boolean;
  simple: boolean;
  navigator: boolean;
  trashView: boolean;
  needsReview: boolean;
  hasAgentSignal: boolean;
  chat: ChatSummary | undefined;
  reminderDue: boolean;
  prAttention: PullRequestAttention | undefined;
};

/**
 * What a row shows. The list re-renders for every open, hover target, focus and
 * selection change, and the motion of the ticket pane, the sidebar and the
 * palette starts in that same commit, so a row re-renders only when what it
 * shows changes. The scope arrives as a new object each render; its parts are
 * compared.
 */
const RowFace = memo(function RowFace({
  ticket,
  grouped,
  headerSaysWord,
  unreadUpdate,
  ...details
}: RowFaceProps) {
  return (
    <>
      {grouped && !details.navigator ? (
        // The group header already shows the status icon visually (list R-02);
        // keep the status in the row's accessible name without a text span.
        <span
          role="img"
          aria-label={statusWord(ticket)}
          className="ticket-row-status"
        />
      ) : grouped ? (
        <span className="ticket-row-status">
          <StatusIcon status={ticket.status} own={ticket.project_status} />
        </span>
      ) : (
        <Tooltip content={statusWord(ticket)}>
          <span className="ticket-row-status">
            <StatusIcon status={ticket.status} own={ticket.project_status} />
          </span>
        </Tooltip>
      )}
      {details.navigator ? (
        <span className="sr-only">{ticket.reference}</span>
      ) : (
        <Reference>{ticket.reference}</Reference>
      )}

      <span className="ticket-title-lane">
        <Tooltip content={ticket.title} overflowOnly>
          <span className="ticket-title">{ticket.title}</span>
        </Tooltip>
        {!headerSaysWord && statusWord(ticket) !== ticket.status && (
          // Read by the row's status glyph, which already has the word.
          <span className="ticket-row-own" aria-hidden="true">
            <StatusIcon
              status={ticket.status}
              own={ticket.project_status}
              size={12}
              decorative
            />
            <span>{statusWord(ticket)}</span>
          </span>
        )}
        {unreadUpdate && (
          <span
            role="img"
            aria-label="Unread update"
            className="ticket-row-unread"
          >
            <StatusDot tone="unread" size={6} />
          </span>
        )}
        {ticket.ticket_type && (
          <span className="sr-only">{ticket.ticket_type.name}</span>
        )}
        <SourcePill ticket={ticket} showOnRowFocus={!details.prAttention} />
      </span>
      {details.navigator ? (
        <RowTime ticket={ticket} navigator trashView={details.trashView} />
      ) : (
        <RowDetails ticket={ticket} {...details} />
      )}
    </>
  );
}, sameRowFace);

function sameRowFace(before: RowFaceProps, after: RowFaceProps): boolean {
  const { scope: a, ...restBefore } = before;
  const { scope: b, ...restAfter } = after;
  return (
    a.showPlan === b.showPlan &&
    a.showProject === b.showProject &&
    a.plans === b.plans &&
    a.projects === b.projects &&
    (Object.keys(restBefore) as (keyof typeof restBefore)[]).every(
      (key) => restBefore[key] === restAfter[key],
    )
  );
}

/** Each mode renders only its own caption or lanes, with shared state labels. */
function RowDetails({
  ticket,
  scope,
  hideContext,
  simple,
  navigator,
  primaryTag,
  icons,
  keyboard,
  trashView,
  needsReview,
  hasAgentSignal,
  workPicker,
  chat,
  reminderDue,
  prAttention,
}: {
  ticket: BrowseTicket;
  scope: RowScope;
  hideContext: boolean;
  simple: boolean;
  navigator: boolean;
  primaryTag?: TicketTagDisplay | undefined;
  icons?: readonly TicketTagDisplay[] | undefined;
  keyboard?: boolean;
  trashView: boolean;
  needsReview: boolean;
  hasAgentSignal: boolean;
  workPicker?: ReactNode;
  chat: ChatSummary | undefined;
  reminderDue: boolean;
  prAttention: PullRequestAttention | undefined;
}) {
  const state = readiness(ticket);
  const context = hideContext ? null : rowContextItem(ticket, scope, false);
  const duplicate = rowContextItem(ticket, scope);
  const unavailable = Boolean(externalSource(ticket)?.unavailable);
  const contextLabel = hideContext
    ? ""
    : (context?.label ?? (ticket.project_id ? "" : "No project"));
  const update = progressSummary(ticket);
  const editingHarness = useEditingHarness();
  const writerId = update?.origin?.agent_id;
  const writerName =
    (writerId && update?.origin?.actor) || update?.editing_agent;
  const harness = editingHarness(update?.editing_agent);
  const due = reminderDue;
  const live = linkedTicketSignal(chat);
  const showState = !hasAgentSignal || needsReview || unavailable;
  const blocker = state.kind === "blocked" ? blockedLabel(state) : null;
  const label =
    prAttention?.label ??
    (needsReview
      ? "Needs review"
      : unavailable
        ? "Source unavailable"
        : live === "approval"
          ? "Approval needed"
          : live === "question"
            ? "Needs reply"
            : live === "working"
              ? "Working"
              : blocker
                ? blocker
                : due
                  ? "Reminder due"
                  : readyForReview(ticket)
                    ? "Ready for review"
                    : duplicate?.kind === "duplicate"
                      ? duplicate.label
                      : "");
  return (
    <>
      {navigator ? (
        <span className="ticket-navigator-caption">
          <Reference>{ticket.reference}</Reference>
          {primaryTag && !primaryTag.icon && (
            <TicketTagPill
              tag={primaryTag}
              size="navigator"
              disclosure="focus"
              keyboard={keyboard ?? false}
            />
          )}
          {!!icons?.length && (
            <span
              className="ticket-navigator-icons"
              style={
                { "--ticket-navigator-icons": icons.length } as CSSProperties
              }
            >
              <RowTags
                tags={icons}
                iconSurface="navigator"
                keyboard={keyboard ?? false}
              />
            </span>
          )}
          {!primaryTag &&
            (!hideContext || label || update || hasAgentSignal) && (
              <span>·</span>
            )}
          {workPicker}
          {!hasAgentSignal &&
            (label === "Working" && chat ? (
              <HarnessMark harness={chat.harness_id} name={chat.harness_name} />
            ) : (!label || label === "Ready for review") && writerId ? (
              <RecordAgentFace id={writerId} />
            ) : (!label || label === "Ready for review") && harness ? (
              <HarnessMark
                harness={harness}
                name={update?.editing_agent ?? harness}
              />
            ) : null)}
          <span
            className="ticket-navigator-summary"
            id={`ticket-caption-${ticket.id}`}
            aria-label={showState && !prAttention && label ? label : undefined}
          >
            {prAttention ? (
              <PullRequestAttentionFlag
                attention={prAttention}
                labelClassName="truncate"
              />
            ) : (
              showState &&
              (label ||
                (update
                  ? `${writerName ?? "You"} · ${progressBrief(update.brief.text)}`
                  : contextLabel))
            )}
          </span>
          <NavigatorTime ticket={ticket} trashView={trashView} />
        </span>
      ) : (
        <>
          {!hasAgentSignal && (
            <span
              className="ticket-row-state"
              data-blocker={
                (blocker !== null && label === blocker) || undefined
              }
              aria-label={prAttention ? undefined : label || undefined}
            >
              {prAttention ? (
                <PullRequestAttentionFlag
                  attention={prAttention}
                  labelClassName="ticket-row-state-label"
                />
              ) : label ? (
                <Tooltip
                  content={label === blocker ? readinessLabel(state) : label}
                >
                  <span
                    className={`ticket-row-state-content ${label === "Working" ? "text-foreground" : label === "Approval needed" ? "text-status-blocked" : ""}`}
                  >
                    {label === "Working" && chat ? (
                      <HarnessMark
                        harness={chat.harness_id}
                        name={chat.harness_name}
                      />
                    ) : label === "Ready for review" ? (
                      writerId ? (
                        <RecordAgentFace id={writerId} />
                      ) : harness ? (
                        <HarnessMark
                          harness={harness}
                          name={update?.editing_agent ?? ""}
                        />
                      ) : (
                        <DesktopIcon name="Bot" size={12} />
                      )
                    ) : label === "Reminder due" ? (
                      <DesktopIcon name="AlarmClock" size={12} />
                    ) : label === duplicate?.label &&
                      duplicate?.kind === "duplicate" &&
                      !needsReview &&
                      !unavailable ? (
                      <StatusIcon status="Duplicate" size={12} decorative />
                    ) : (
                      <StatusDot
                        tone={label === blocker ? "blocked" : "attention"}
                        size={6}
                      />
                    )}
                    <span className="ticket-row-state-label">{label}</span>
                    {label === "Working" && (
                      <Spinner size={12} aria-hidden="true" />
                    )}
                  </span>
                </Tooltip>
              ) : null}
            </span>
          )}
          <span className="ticket-row-context" data-kind={context?.kind}>
            {contextLabel && (
              <>
                <ContextIcon kind={context?.kind ?? "unlinked"} />
                <span className="ticket-row-context-label">{contextLabel}</span>
              </>
            )}
          </span>
        </>
      )}
      {!navigator && (
        <RowTime ticket={ticket} navigator={false} trashView={trashView} />
      )}
      {!navigator && !simple && (
        <span className="ticket-row-update">
          {writerName ? (
            <>
              {writerId ? (
                <RecordAgentFace id={writerId} />
              ) : harness ? (
                <HarnessMark harness={harness} name={writerName} decorative />
              ) : (
                <DesktopIcon name="Bot" size={12} />
              )}
              <span>{writerName}:</span>
              <span className="ticket-row-update-brief">
                {progressBrief(update.brief.text)}
                {update.brief.truncated ? "…" : ""}
              </span>
            </>
          ) : (
            contextLabel
          )}
        </span>
      )}
    </>
  );
}

/** The field the list is sorted by, whose value ends each row. */
const SortedBy = createContext<ProjectField | undefined>(undefined);

/** A time's length in Latin characters; a CJK glyph takes two. */
function timeWidth(label: string) {
  return label.length + (label.match(/[\u2e80-\uffff]/g)?.length ?? 0);
}

/** A row's end: its age, or the value of the field the list is sorted by. */
function visibleAge(
  ticket: BrowseTicket,
  now: number,
  navigator: boolean,
  trashView: boolean,
  sortedBy: ProjectField | undefined,
) {
  if (sortedBy) return sortedValue(sortedBy, ticket);
  if (!ticket.updated_at) return "—";
  // The Trash ledger has a fixed time column and its title already says Trashed.
  const prefix = ticket.trashed && (navigator || !trashView) ? "Trashed " : "";
  return `${prefix}${compactAgo(ticket.updated_at, now)}`;
}

function NavigatorTime({
  ticket,
  trashView,
}: {
  ticket: BrowseTicket;
  trashView: boolean;
}) {
  const sortedBy = useContext(SortedBy);
  const text = useNowSelector((now) =>
    visibleAge(ticket, now, true, trashView, sortedBy),
  );
  return (
    <span className="ticket-row-time" aria-hidden>
      {text}
    </span>
  );
}

function RowTime({
  ticket,
  navigator,
  trashView,
}: {
  ticket: BrowseTicket;
  navigator: boolean;
  trashView: boolean;
}) {
  const updatedAt = ticket.updated_at;
  const sortedBy = useContext(SortedBy);
  // A screen reader hears what the value is, too.
  const value = sortedBy ? sortedValue(sortedBy, ticket) : "";
  const heard = sortedBy
    ? `${sortedBy.name}: ${value === "—" ? "Empty" : value}`
    : null;
  const labels = useNowSelector((now) =>
    !sortedBy && updatedAt
      ? `${ago(updatedAt, now)}\0${visibleAge(ticket, now, navigator, trashView, undefined)}`
      : "",
  );
  const separator = labels.indexOf("\0");
  const agoLabel = separator >= 0 ? labels.slice(0, separator) : "";
  const ageLabel = sortedBy
    ? value
    : separator >= 0
      ? labels.slice(separator + 1)
      : "";
  return (
    <span className="ticket-row-time">
      {updatedAt ? (
        <Tooltip
          content={`${ticket.trashed ? "Trashed " : ""}${formatDateTime(updatedAt)}`}
        >
          <time dateTime={updatedAt}>
            <span className="sr-only">
              {heard ?? `${ticket.trashed ? "Trashed" : "Updated"} ${agoLabel}`}
            </span>
            <span aria-hidden>{ageLabel}</span>
          </time>
        </Tooltip>
      ) : (
        <span aria-label={heard ? undefined : "Update time unknown"}>
          {heard ? (
            <>
              <span className="sr-only">{heard}</span>
              <span aria-hidden>{value}</span>
            </>
          ) : (
            "—"
          )}
        </span>
      )}
    </span>
  );
}
