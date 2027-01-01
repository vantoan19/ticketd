import { TicketTypeDisclosure } from "@/features/ticket-types/TicketTypeDisclosure";
import { useWorkflowSetup } from "@/lib/workspace-reads/workflow-setup";
import type { Workflow } from "@/lib/api/workflow-contract";
import { useTicketTypeDescriptions } from "@/features/ticket-types/use-ticket-type-descriptions";
import {
  isBoardColumnUnavailable,
  readBoardScroll,
} from "./ticket-board-scroll";
import { revealAfterLayout, watchManualScroll } from "./reveal-after-layout";
import {
  createContext,
  memo,
  use,
  useContext,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
} from "react";
import { m } from "motion/react";
import { Spinner } from "@/components/ui/spinner";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { useEditingHarness } from "@/features/chats/editing-harness";
import {
  liveTicketAgents,
  requestLabel,
  ticketAgentDetails,
  ticketAgentRequests,
  type TicketAgent,
} from "@/features/chats/ticket-agents";
import { useTicketAgentDigest } from "@/features/chats/use-ticket-agents";
import { TicketAgentSignal } from "./TicketAgentSignal";
import { linkedTicketSignal } from "./ticket-agent-state";
import { useNearStill } from "@/features/attachments/attachment-still";
import {
  InboxAttentionContext,
  useInboxBadge,
  useTicketReminders,
} from "./use-inbox-attention";
import {
  ariaKeyShortcuts,
  matchesShortcut,
  shortcutLabel,
} from "@/lib/shortcuts";
import { Card } from "@/components/ui/card";
import { Button } from "@/components/ui/button";
import { Count } from "@/components/ui/count";
import { IconButton } from "@/components/ui/icon-button";
import { Pager } from "@/components/ui/pager";
import { Reference } from "@/components/ui/reference";
import { StatusDot } from "@/components/ui/status-dot";
import { FailureCaption } from "@/components/ui/failure-alert";
import { Tooltip } from "@/components/ui/tooltip";
import { Arrival } from "@/components/ui/motion";
import { blur, enterTransition, rise, spring } from "@/lib/motion-tokens";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { useStatusLine } from "@/components/ui/use-status-line";
import { useNowSelector } from "@/lib/use-now";
import { BoardColumnSkeleton } from "./BoardColumnSkeleton";
import { BoardQuickLook } from "./BoardQuickLook";
import { coverAttachment, type CoverImage } from "./board-cover";
import { useWaitingDelay } from "@/lib/waiting";
import { emptyCopy } from "@/lib/empty-copy-views";
import type {
  BrowseTicket,
  Project,
  ProjectField,
  ProjectStatusColumn,
} from "@/lib/api/client";
import { FailureState } from "@/components/ui/failure-alert";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { useMenuParts } from "@/components/ui/menu-parts";
import { useConflicts } from "@/features/sync-review/use-conflicts";
import { ConfirmLeaveDuplicate } from "./ConfirmLeaveDuplicate";
import { Duplicates } from "./Duplicates";
import { RowTags } from "./RowTags";
import { TicketTagPill } from "./TicketTagPill";
import {
  ticketTagDisplay,
  ticketTagLabel,
  useTicketTagDisplay,
} from "./ticket-tag-display";
import {
  isPromoteClick,
  type RecordClickOptions,
} from "@/features/tabs/record-tab-navigation";
import { ColumnStarts } from "@/features/workflow/Starts";
import { useStarts } from "@/features/workflow/use-starts";
import { StatusIcon } from "./StatusIcon";
import { AssignedFace } from "./AssignedFace";
import { assignedName } from "./agent-picking";
import { SourcePill } from "./TicketList";
import { CardFields } from "./CardFields";
import { PullRequestAttentionFlag } from "./PullRequestAttentionFlag";
import {
  usePullRequestAttention,
  type PullRequestAttention,
} from "./use-pull-request-attention";
import {
  progressSummary,
  readiness,
  blockedLabel,
  readyForReview,
  rowContextItem,
  type RowContextKind,
} from "./ticket-row";
import {
  externalSource,
  ticketStatusChoices,
  ticketStatusOptions,
  ticketWorkflowColumns,
} from "./ticket-source";
import {
  builtInBoardColumns,
  columnById,
  columnSpec,
  namedStatus,
  canDropInStatusColumn,
  type BoardColumnSpec,
} from "./board-columns";
import { useWorkspaceStatusColumns } from "./workspace-statuses";
import { useWorkspaceFieldColumns } from "./workspace-fields";
import { withWorkspaceFields } from "./fields";
import { statusWord } from "@/lib/statuses";
import type { TicketWorkspace } from "./useTicketWorkspace";
import type { BoardMove } from "./useBoardStatus";
import { useBoardDrag } from "./useBoardDrag";
import {
  FlightCard,
  MoveWatch,
  TakesItsInitial,
  type Flight,
} from "./board-motion";
import { columnArrivals } from "./column-motion";
import "./ticket-board.css";
import { TicketContextTarget } from "./TicketContextTarget";
import type { PlanChoice } from "./ticket-actions-support";

/** Cards the board reads per column at a time (useTicketBoard). */
const BOARD_PAGE = 50;
/**
 * Any column can fold to a 40px header; these kinds start folded until someone
 * opens them. Which columns are folded is kept in memory for the session.
 */
const FOLDED_BY_DEFAULT = new Set(["Canceled", "Duplicate"]);
const BoardMarkers = createContext<
  ReturnType<typeof ticketTagDisplay> & {
    typeDescriptions: ReadonlyMap<string, string>;
    workflows?: readonly Workflow[] | undefined;
  }
>({ ...ticketTagDisplay(), typeDescriptions: new Map() });
const NO_AGENTS: readonly TicketAgent[] = [];
const EMPTY_ANIMATE = {};
type BoardHighlight =
  | { kind: "prerequisite"; reference: string; dependent: string }
  | { kind: "plan"; id: string; name: string };
type HighlightInput = "pointer" | "focus";
type CardFieldDisplay = { fields: ProjectField[]; agentOnCards: boolean };
const noHighlight = {
  pointer: null,
  focus: null,
  latest: "focus" as HighlightInput,
};
const highlightOutline = "outline-1 -outline-offset-1 outline-ring";

/**
 * The status board (DESIGN.md section 6, S5). Columns share the width
 * between 220 and 320px; Canceled and Duplicate fold to 40px headers, so the
 * whole workflow fits at 1280px. A drop or a status choice moves the card at
 * once with "Saving…" and a dashed slot where it was; the outcome is said in
 * the pane's status line with Undo, and a failure puts the card back with the
 * reason on it. Nothing is inserted above the columns.
 */
export function TicketBoard({
  workspace,
  onOpen,
  onAdd,
  empty,
  visible = true,
  reveal: revealTarget,
  onRevealed,
}: {
  workspace: TicketWorkspace;
  onOpen: (reference: string, options?: RecordClickOptions) => void;
  /**
   * The view's empty state, when nothing matches at all: drawn once in place
   * of six empty columns (BD-06).
   */
  empty?: React.ReactNode;
  /** False while another pane covers or hides the board (e.g. narrow detail). */
  visible?: boolean;
  /** Starts a ticket in a status; absent where nothing can be added. */
  onAdd?: ((status: string, trigger: HTMLButtonElement) => void) | undefined;
  /** A ticket reference to scroll into view (unfolding its column if folded). */
  reveal?: string | null;
  onRevealed?: () => void;
}) {
  const { statusAction } = workspace;
  const workspaceStatuses = useWorkspaceStatusColumns();
  const workspaceFields = useWorkspaceFieldColumns();
  const cardFieldsFor = useMemo(() => {
    const ofProject = (project?: Project): CardFieldDisplay => {
      const overrides = project?.field_overrides;
      const fields = withWorkspaceFields(
        workspaceFields,
        project?.fields,
        project?.name,
        overrides,
      );
      // An excluded placement is absent from the effective fields.
      const agentOnCards =
        fields.find(({ type }) => type === "agent")?.on_cards ??
        !workspaceFields.some(
          (field) =>
            field.type === "agent" &&
            overrides?.some(({ id, excluded }) => id === field.id && excluded),
        );
      return { fields, agentOnCards };
    };
    const unlinked = ofProject();
    const byProject = new Map(
      workspace.projects.map((project) => [project.id, ofProject(project)]),
    );
    return (ticket: BrowseTicket) =>
      (ticket.project_id === null
        ? undefined
        : byProject.get(ticket.project_id)) ?? unlinked;
  }, [workspaceFields, workspace.projects]);
  const digest = useTicketAgentDigest();
  const agentsFor = (ticket: BrowseTicket) =>
    digest ? (digest.get(ticket.id) ?? NO_AGENTS) : undefined;
  // Read the full attention context only when no host digest is supplied.
  const fallbackChats =
    digest === null ? (use(InboxAttentionContext)?.chats ?? []) : [];
  // Waiting for a person: an approval or a question, read as the card reads it.
  const waits = (ticket: BrowseTicket) => {
    const agents = agentsFor(ticket);
    if (agents) return ticketAgentRequests(liveTicketAgents(agents)).length > 0;
    return fallbackChats.some((chat) => {
      const signal = linkedTicketSignal(chat);
      return (
        (signal === "approval" || signal === "question") &&
        chat.tickets.some((item) => item.reference === ticket.reference)
      );
    });
  };
  const boardTickets = useMemo(
    () => workspace.board.columns.flatMap((column) => column.tickets),
    [workspace.board.columns],
  );
  const [highlights, setHighlights] = useState<
    Record<HighlightInput, BoardHighlight | null> & { latest: HighlightInput }
  >(noHighlight);
  const highlight =
    highlights[highlights.latest] ?? highlights.focus ?? highlights.pointer;
  const pullRequestAttention = usePullRequestAttention(boardTickets);
  const waitingColumns = useWaitingDelay(
    workspace.board.columns.some(
      (column) => column.loading && column.total === null,
    ),
  );
  const tagDisplay = useTicketTagDisplay(
    workspace.board.columns.some((column) =>
      column.tickets.some((ticket) => ticket.tags.length > 0),
    ),
  );
  const hasTypes =
    visible && boardTickets.some(({ ticket_type }) => !!ticket_type);
  const typeDescriptions = useTicketTypeDescriptions(hasTypes);
  const workflows = useWorkflowSetup(hasTypes).value?.workflows;
  const markers = useMemo(
    () => ({ ...tagDisplay, typeDescriptions, workflows }),
    [tagDisplay, typeDescriptions, workflows],
  );
  // One message stands in for the Board when not a single column could be read.
  const allFailed =
    workspace.board.columns.length > 0 &&
    workspace.board.columns.every(
      (column) => column.failed && column.total === null,
    );
  // Columns are the statuses, so only the other filters can empty one.
  const narrowed = Boolean(
    workspace.query ||
    workspace.tags ||
    workspace.tagGroups.length ||
    workspace.typeFilterActive ||
    workspace.family ||
    workspace.plan !== workspace.navigation.plan ||
    workspace.availability,
  );
  const {
    board: boardRef,
    preview,
    drag,
    start,
    open,
  } = useBoardDrag(workspace);
  const activeHighlight = visible && !empty && !drag ? highlight : null;
  const statusLine = useStatusLine();
  const { notice, noticeUndo, dismissNotice } = statusAction;
  useEffect(() => {
    if (!notice) return;
    statusLine.show({
      message: notice,
      ...(noticeUndo && { undo: noticeUndo }),
    });
    dismissNotice();
  }, [notice, noticeUndo, dismissNotice, statusLine]);
  const previousMoves = useRef(statusAction.moves);
  const [settlingSlots, setSettlingSlots] = useState<
    ReadonlyMap<string, BoardMove>
  >(new Map());
  useEffect(() => {
    const completed = [...previousMoves.current].filter(
      ([reference]) =>
        !statusAction.moves.has(reference) && !statusAction.failures[reference],
    );
    previousMoves.current = statusAction.moves;
    if (completed.length)
      setSettlingSlots((old) => new Map([...old, ...completed]));
  }, [statusAction.moves, statusAction.failures]);
  useEffect(() => {
    if (!settlingSlots.size) return;
    // The slot closes on the smooth spring (board-slot-collapse).
    const timer = window.setTimeout(
      () => setSettlingSlots(new Map()),
      spring("smooth").duration * 1000,
    );
    return () => window.clearTimeout(timer);
  }, [settlingSlots]);
  // Cards that changed column fly there (board-motion); each lands with the
  // arrival fill once it has settled.
  const [flights, setFlights] = useState<readonly Flight[]>([]);
  const [arrivals, setArrivals] = useState<ReadonlyMap<string, number>>(
    new Map(),
  );
  const addFlights = useCallback((added: readonly Flight[]) => {
    setFlights((old) => [
      ...old.filter(
        (flight) => !added.some((a) => a.reference === flight.reference),
      ),
      ...added,
    ]);
  }, []);
  const land = useCallback((landed: Flight) => {
    setFlights((old) =>
      old.filter((flight) => flight.serial !== landed.serial),
    );
    setArrivals((old) =>
      new Map(old).set(landed.reference, (old.get(landed.reference) ?? 0) + 1),
    );
  }, []);
  // Cards that arrive from out of sight enter (MoveWatch). `now` is the ones
  // of the last change of columns; a card that enters is mounted anew, once,
  // which `serials` keeps from repeating on later changes.
  const [entering, setEntering] = useState<{
    serials: ReadonlyMap<string, number>;
    now: ReadonlySet<string>;
  }>({ serials: new Map(), now: new Set() });
  const enter = useCallback((references: readonly string[]) => {
    setEntering((old) =>
      references.length === 0 && old.now.size === 0
        ? old
        : {
            now: new Set(references),
            serials: new Map([
              ...old.serials,
              ...references.map(
                (reference) =>
                  [reference, (old.serials.get(reference) ?? 0) + 1] as const,
              ),
            ]),
          },
    );
  }, []);
  // A folded column opens by revealing from its 40px; folding fades the 40px
  // header in. The mark stays until another column changes.
  const [columnReveal, setColumnReveal] = useState<{
    status: string;
    kind: "open" | "fold";
  } | null>(null);
  useEffect(() => {
    if (columnReveal?.kind !== "open") return;
    boardRef.current
      ?.querySelector(`[data-board-status="${columnReveal.status}"]`)
      // The board scrolls when the column opens beyond its edge.
      ?.scrollIntoView?.({
        block: "nearest",
        inline: "nearest",
        behavior: spring("smooth").duration > 0 ? "smooth" : "auto",
      });
  }, [columnReveal, boardRef]);
  const { conflicts } = useConflicts();
  const needsReview = useMemo(() => {
    const ids = new Set<string>();
    for (const item of conflicts) {
      if (item.kind === "ticket") ids.add(item.id);
    }
    return ids;
  }, [conflicts]);
  const reminders = useTicketReminders();
  const hasReminders = (reminders?.size ?? 0) > 0;
  const reminderNow = useNowSelector((now) => (hasReminders ? now : 0));
  const badge = useInboxBadge();
  const unreadRefs = useMemo(() => {
    const refs = new Set<string>();
    if (!badge) return refs;
    for (const entry of badge.entries) {
      if (entry.kind === "activity" && !entry.read && entry.reference) {
        refs.add(entry.reference);
      }
    }
    return refs;
  }, [badge]);
  const isReminderDue = (reference: string) => {
    const reminder = reminders?.get(reference);
    return Boolean(reminder && Date.parse(reminder) <= reminderNow);
  };
  const projectById = useMemo(
    () => new Map(workspace.projects.map((project) => [project.id, project])),
    [workspace.projects],
  );
  // A Board spanning scopes can have different Automation coverage on each card.
  const oneProject = projectById.get(workspace.navigation.project);
  const singleStartScope =
    Boolean(oneProject) || workspace.navigation.project === "unlinked";
  const boardStarts = useStarts(singleStartScope);
  const source = workspace.board.source ?? builtInBoardColumns;
  const ownColumns = Boolean(source.defaultColumn);
  // A kind without a status of the Project has a column only while it has tickets.
  const shownColumns = workspace.board.columns.filter(
    (column) =>
      // A column that failed to load stays, to say so and offer Retry.
      !column.hideWhenEmpty ||
      column.failed ||
      column.total ||
      column.tickets.length > 0,
  );
  // On a kind Board named statuses need room on the cards.
  const customized =
    ownColumns ||
    Boolean(source.filterStatuses?.length) ||
    (workspace.navigation.project === "all" &&
      (workspaceStatuses.length > 0 ||
        workspace.projects.some((item) => item.statuses?.length)));
  // A drop on a kind uses that kind's default for this ticket.
  const target =
    drag?.target && columnById(source, drag.target).kind === drag.target
      ? drag.target
      : null;
  const targetStatuses =
    target && drag
      ? ticketWorkflowColumns(
          drag.ticket,
          workspace.projects,
          workspaceStatuses,
          workflows,
        )
      : undefined;
  const becomes =
    target && targetStatuses?.length
      ? (targetStatuses.find((item) => item.kind === target && item.default)
          ?.name ?? target)
      : undefined;
  // What the person folded or opened; other columns follow their kind.
  const [foldChoices, setFoldChoices] = useState<ReadonlyMap<string, boolean>>(
    new Map(),
  );
  const folded: ReadonlySet<string> = useMemo(
    () =>
      new Set(
        workspace.board.columns
          .map(columnSpec)
          .filter(
            ({ id, kind }) =>
              foldChoices.get(id) ?? FOLDED_BY_DEFAULT.has(kind),
          )
          .map(({ id }) => id),
      ),
    [workspace.board.columns, foldChoices],
  );
  const setFolds = (ids: string[], value: boolean) =>
    setFoldChoices(
      (old) => new Map([...old, ...ids.map((id) => [id, value] as const)]),
    );
  const unfold = (...ids: string[]) => setFolds(ids, false);
  const fold = (id: string) => setFolds([id], true);
  const unfolded: ReadonlySet<string> = useMemo(
    () =>
      new Set(
        workspace.board.columns
          .map((column) => columnSpec(column).id)
          .filter((id) => !folded.has(id)),
      ),
    [workspace.board.columns, folded],
  );
  // A card the person moves into a folded column opens that column, so the
  // card (and focus on its status trigger) never disappears into it.
  const [moved, setMoved] = useState<ReadonlySet<string>>(new Set());
  const moving = [
    ...statusAction.pending,
    ...(statusAction.review ? [statusAction.review.ticket.reference] : []),
  ].filter((reference) => !moved.has(reference));
  if (moving.length > 0) setMoved(new Set([...moved, ...moving]));
  const landed = workspace.board.columns.filter(
    (column) =>
      folded.has(columnSpec(column).id) &&
      column.tickets.some(
        (ticket) =>
          moved.has(ticket.reference) &&
          !statusAction.pending.has(ticket.reference),
      ),
  );
  if (landed.length > 0) {
    const arrived = new Set(
      landed.flatMap((column) => column.tickets.map((t) => t.reference)),
    );
    setMoved(new Set([...moved].filter((r) => !arrived.has(r))));
    const ids = landed.map((column) => columnSpec(column).id);
    unfold(...ids);
    const [first] = ids;
    if (first) setColumnReveal({ status: first, kind: "open" });
  }
  // A palette jump targeting a card inside a folded column unfolds that column
  // before scrolling the card into view.
  const revealColumn = revealTarget
    ? workspace.board.columns.find((column) =>
        column.tickets.some((ticket) => ticket.reference === revealTarget),
      )
    : undefined;
  const revealColumnId = revealColumn && columnSpec(revealColumn).id;
  if (revealColumnId && folded.has(revealColumnId)) {
    unfold(revealColumnId);
    setColumnReveal({ status: revealColumnId, kind: "open" });
  }
  const prevUnfolded = useRef<ReadonlySet<string>>(unfolded);
  useLayoutEffect(() => {
    const board = boardRef.current;
    const saved = workspace.boardScroll();
    if (!board || !saved) {
      prevUnfolded.current = unfolded;
      return;
    }
    const next = new Set(prevUnfolded.current);
    for (const status of next) if (!unfolded.has(status)) next.delete(status);
    for (const status of unfolded) {
      if (next.has(status)) continue;
      const column = workspace.board.columns.find(
        (item) => columnSpec(item).id === status,
      );
      if (!column || isBoardColumnUnavailable(column, saved.limits?.[status]))
        continue;
      const top = saved.columns[status];
      const body = board.querySelector<HTMLElement>(
        `[data-board-status="${status}"] .board-column-body`,
      );
      if (body && top) body.scrollTop = top;
      next.add(status);
    }
    prevUnfolded.current = next;
  }, [unfolded, workspace.board.columns, workspace, boardRef]);
  const revealColumnFolded = revealColumnId
    ? folded.has(revealColumnId)
    : false;
  const revealCardId =
    visible && !empty && revealTarget && revealColumn && !revealColumnFolded
      ? (revealColumn.tickets.find((item) => item.reference === revealTarget)
          ?.id ?? null)
      : null;
  useEffect(() => {
    if (!visible || empty || !revealTarget) return;
    if (revealColumnFolded) return;
    if (!revealCardId) {
      const boardEl = boardRef.current;
      if (!boardEl) return;
      return watchManualScroll(
        [
          boardEl,
          ...[...unfolded].flatMap((status) => {
            const body = boardEl.querySelector<HTMLElement>(
              `[data-board-status="${status}"] .board-column-body`,
            );
            return body ? [body] : [];
          }),
        ],
        () => onRevealed?.(),
      );
    }
    const card = boardRef.current?.querySelector<HTMLElement>(
      `[data-board-reference="${revealTarget}"]`,
    );
    if (!card) return;
    return revealAfterLayout({
      target: card,
      scrollers: [
        card.closest<HTMLElement>(".board-column-body"),
        boardRef.current,
      ],
      inline: true,
      onDone: () => onRevealed?.(),
      onCancel: () => onRevealed?.(),
    });
  }, [
    visible,
    empty,
    revealTarget,
    revealColumnFolded,
    revealCardId,
    unfolded,
    boardRef,
    onRevealed,
  ]);
  // "Show 50 more": the next cards land where the button was. For a moment a
  // click there is ignored, and keyboard focus moves to the first new card,
  // so a double click never opens a card that slid under the pointer (BD-09).
  const arriving = useRef<{
    status: string;
    from: number;
    focused: boolean;
  } | null>(null);
  const guardUntil = useRef(0);
  const lengths = workspace.board.columns.map(
    (column) => column.tickets.length,
  );
  const lengthKey = lengths.join(",");
  useEffect(() => {
    const pending = arriving.current;
    if (!pending) return;
    const column = workspace.board.columns.find(
      (item) => columnSpec(item).id === pending.status,
    );
    if (!column || column.loading || column.tickets.length <= pending.from)
      return;
    arriving.current = null;
    guardUntil.current = Date.now() + 400;
    const first = column.tickets[pending.from];
    if (pending.focused && first)
      boardRef.current
        ?.querySelector<HTMLElement>(
          `[data-board-reference="${first.reference}"]`,
        )
        ?.focus();
  }, [lengthKey, workspace.board.columns, boardRef]);
  // Cards are memoized, so what they call is the same object on every render.
  const latest = useRef({ statusAction, start, open, onOpen });
  useEffect(() => {
    latest.current = { statusAction, start, open, onOpen };
  });
  const [cardActions] = useState<CardActions>(() => ({
    pointerDown: (event, ticket) => latest.current.start(event, ticket),
    click: (event, reference) => {
      if (Date.now() < guardUntil.current) return;
      if (latest.current.open(event.currentTarget, event.detail)) {
        if (isPromoteClick(event)) {
          latest.current.onOpen(reference, { promote: true });
        } else {
          latest.current.onOpen(reference);
        }
      }
    },
    choose: (ticket, choice) =>
      void latest.current.statusAction.choose(
        ticket,
        choice.kind,
        namedStatus(choice),
      ),
    retry: (reference) => latest.current.statusAction.retry(reference),
    openTicket: (reference) => latest.current.onOpen(reference),
    highlight: (input, target) =>
      setHighlights((current) => {
        const nextLatest = target ? input : current.latest;
        if (current[input] === target && current.latest === nextLatest) {
          return current;
        }
        return {
          ...current,
          [input]: target,
          latest: nextLatest,
        };
      }),
  }));
  // Choosing Board: the columns fade up left to right.
  const columnEnter = columnArrivals(shownColumns.length);
  // Read the spring once for all cards and columns. Held keys and reduced
  // motion change the tokens for the next motion.
  const rawSmooth = spring("smooth");
  const smooth = useMemo(
    () => ({ duration: rawSmooth.duration, ease: rawSmooth.ease }),
    [rawSmooth.duration, rawSmooth.ease],
  );
  // Columns that open or fold move the ones after them (see layoutDependency).
  const foldedKey = [...folded].join(",");
  const menu = useMemo(
    () => ({ projects: workspace.projects, plans: workspace.plans }),
    [workspace.projects, workspace.plans],
  );
  const scope = {
    showPlan: !workspace.navigation.plan,
    showProject: workspace.navigation.project === "all",
    plans: workspace.plans,
    projects: workspace.projects,
    workspaceStatuses,
  };
  const reviewed =
    statusAction.review && columnById(source, statusAction.review.status);
  const statusLayout = workspace.statusLayout;
  if (!statusLayout.ready)
    return (
      <div className="ticket-scroll">
        {statusLayout.failure ? (
          <FailureState
            failure={statusLayout.failure}
            onRetry={statusLayout.retry}
          />
        ) : (
          <div className="board-read-error" role="status">
            <Spinner /> Loading Workspace statuses…
          </div>
        )}
      </div>
    );
  return (
    <BoardMarkers value={markers}>
      {reviewed?.kind === "Duplicate" && statusAction.review && (
        <Duplicates
          ticket={statusAction.review.ticket}
          open
          title={`Mark ${statusAction.review.ticket.reference} as a duplicate`}
          description={`${statusAction.review.ticket.reference} keeps its description and history and becomes Duplicate. Review what points at it.`}
          refresh={statusAction.completeDuplicate}
          onApplyStart={statusAction.beginDuplicate}
          onApplyFailure={statusAction.reconcileDuplicate}
          onOpenChange={(open) => {
            if (!open) statusAction.cancelReview();
          }}
          returnFocus={statusAction.returnFocus}
        />
      )}
      <ConfirmLeaveDuplicate
        canonical={statusAction.review?.ticket.duplicate_of ?? ""}
        status={
          reviewed && reviewed.kind !== "Duplicate"
            ? (statusAction.review?.own?.name ?? reviewed.name)
            : null
        }
        returnFocus={statusAction.returnFocus}
        onCancel={statusAction.cancelReview}
        onConfirm={() => {
          if (reviewed) statusAction.confirmLeave(reviewed.id);
        }}
      />
      {allFailed && (
        <div className="ticket-scroll">
          <FailureState
            failure={{
              code: "failed",
              title: "Couldn’t load tickets",
              sentence:
                "Nothing was changed. Try again, or open Details to see why.",
              action: "retry",
              details: workspace.board.columns[0]?.error ?? "",
            }}
            onRetry={() => void workspace.board.retryFailed()}
          />
        </div>
      )}
      {workspace.board.countsFailed && !allFailed && (
        <div className="board-read-error" role="status">
          <span>Couldn’t load Board totals.</span>
          <Button
            variant="outline"
            size="sm"
            onClick={() => void workspace.board.retryFailed()}
          >
            Retry
          </Button>
        </div>
      )}
      {statusLayout.failure && (
        <div className="board-read-error" role="status">
          <FailureState
            size="inline"
            failure={statusLayout.failure}
            onRetry={statusLayout.retry}
          />
        </div>
      )}
      {empty && <div className="ticket-scroll">{empty}</div>}
      <div
        ref={boardRef}
        hidden={Boolean(empty) || allFailed}
        className="ticket-board"
        data-relations={
          activeHighlight?.kind === "prerequisite" ? "ticket" : undefined
        }
        data-dragging={drag ? "" : undefined}
        data-own-statuses={customized ? "" : undefined}
        role="region"
        aria-label="Ticket status board"
        tabIndex={-1}
        // The columns scroll inside the board; a scroll does not bubble, but
        // its capture does, so one place remembers all of them.
        onScrollCapture={(event) => {
          const board = event.currentTarget;
          const target = event.target;
          const saved = workspace.boardScroll();
          if (target === board) {
            workspace.rememberBoard({
              left: board.scrollLeft,
              columns: saved?.columns ?? {},
            });
            return;
          }
          if (
            target instanceof HTMLElement &&
            target.classList.contains("board-column-body")
          ) {
            const status = target.closest<HTMLElement>("[data-board-status]")
              ?.dataset.boardStatus;
            if (!status) return;
            const column = workspace.board.columns.find(
              (item) => columnSpec(item).id === status,
            );
            if (
              column &&
              isBoardColumnUnavailable(column, saved?.limits?.[status])
            ) {
              return;
            }
            const columns = { ...(saved?.columns ?? {}) };
            if (target.scrollTop) columns[status] = target.scrollTop;
            else delete columns[status];
            workspace.rememberBoard({ left: board.scrollLeft, columns });
            return;
          }
          const unavailable = new Set(
            workspace.board.columns
              .filter((column) =>
                isBoardColumnUnavailable(
                  column,
                  saved?.limits?.[columnSpec(column).id],
                ),
              )
              .map((column) => columnSpec(column).id),
          );
          workspace.rememberBoard(
            readBoardScroll(board, saved?.columns, unavailable),
          );
        }}
        onKeyDown={(event) => {
          if (
            event.defaultPrevented ||
            !(event.target instanceof Node) ||
            !event.currentTarget.contains(event.target)
          )
            return;
          if (event.key === "Escape" && highlight && !drag) {
            event.preventDefault();
            event.stopPropagation();
            setHighlights(noHighlight);
          }
          if (!event.key.startsWith("Arrow")) return;
          const board = event.currentTarget;
          const origin =
            event.target instanceof Element
              ? event.target.closest<HTMLElement>(
                  "[data-board-reference], .board-column-fold, .board-column-header",
                )
              : null;
          const column = origin?.closest("[data-board-status]");
          if (!board || !column) return;
          const columns = Array.from(
            board.querySelectorAll("[data-board-status]"),
          );
          const cards = Array.from(
            column.querySelectorAll<HTMLElement>("[data-board-reference]"),
          );
          const index = origin ? cards.indexOf(origin) : 0;
          let target: HTMLElement | undefined;
          if (event.key === "ArrowUp" || event.key === "ArrowDown")
            target = cards[index + (event.key === "ArrowDown" ? 1 : -1)];
          else {
            const next =
              columns[
                columns.indexOf(column) + (event.key === "ArrowRight" ? 1 : -1)
              ];
            const nextCards = next?.querySelectorAll<HTMLElement>(
              "[data-board-reference]",
            );
            target =
              nextCards?.[Math.max(0, Math.min(index, nextCards.length - 1))] ??
              next?.querySelector<HTMLElement>(
                ".board-column-fold, .board-column-header",
              ) ??
              undefined;
          }
          event.preventDefault();
          target?.focus();
        }}
      >
        {shownColumns.map((column, position) => {
          const { tickets: items, total, loading, error } = column;
          // `status` is the column's ID, which on a built-in column is the
          // status's name; `kind` and `name` say what it is.
          const spec = columnSpec(column);
          const { id: status, kind, name, color } = spec;
          const canAdd =
            onAdd &&
            kind !== "Duplicate" &&
            !spec.unmapped &&
            !spec.waiting &&
            (!source.namedWorkflow ||
              (workspace.typeFilter?.ids.length === 1 &&
                !workspace.typeFilter.include_empty));
          // The card's own column is not refused, only not a place to drop.
          const allowed =
            drag && status !== source.columnOf(drag.ticket)
              ? canDropInStatusColumn(
                  drag.ticket,
                  spec,
                  workspace.projects,
                  workspaceStatuses,
                  source.namedWorkflow,
                ) && ticketStatusChoices(drag.ticket).includes(kind)
              : undefined;
          const isFolded = folded.has(status);
          const foldedPrerequisite =
            isFolded &&
            activeHighlight?.kind === "prerequisite" &&
            items.some(
              (ticket) => ticket.reference === activeHighlight.reference,
            )
              ? activeHighlight.reference
              : null;
          const columnProps = {
            "data-board-status": status,
            "data-drop-allowed": allowed,
            "data-drop-target": drag?.target === status || undefined,
            "aria-label": `${name} column`,
            "data-reveal":
              columnReveal?.status === status ? columnReveal.kind : undefined,
          };
          // A move's old place: a dashed slot until the core confirms it.
          const slots = isFolded
            ? []
            : [
                ...new Map([...settlingSlots, ...statusAction.moves]).entries(),
              ].filter(([, move]) => move.status === status);
          // Cards that wait for a person come first; the rest keep their order.
          const waiting: BrowseTicket[] = [];
          const rest: BrowseTicket[] = [];
          for (const ticket of items) {
            if (waits(ticket)) waiting.push(ticket);
            else rest.push(ticket);
          }
          const ordered = waiting.length > 0 ? [...waiting, ...rest] : items;
          const waitingSet = waiting.length > 0 ? new Set(waiting) : null;
          // A slot's index counts the core's order; this is its place here.
          const slotPlace = (reference: string, move: BoardMove) => {
            const moved = boardTickets.find((t) => t.reference === reference);
            const before = items.slice(0, move.index);
            const ahead = waitingSet
              ? before.filter((t) => waitingSet.has(t)).length
              : 0;
            return moved && waits(moved)
              ? ahead
              : waiting.length + before.length - ahead;
          };
          const cards = isFolded
            ? []
            : ordered.map((ticket, index) => (
                <BoardCard
                  key={`${ticket.id}:${entering.serials.get(ticket.reference) ?? 0}`}
                  ticket={ticket}
                  fieldDisplay={cardFieldsFor(ticket)}
                  agents={agentsFor(ticket)}
                  place={`${status}:${index}`}
                  fresh={
                    !revealTarget &&
                    (workspace.board.fresh.has(ticket.id) ||
                      entering.now.has(ticket.reference))
                  }
                  flying={flights.some((f) => f.reference === ticket.reference)}
                  arrival={arrivals.get(ticket.reference)}
                  {...scope}
                  smooth={smooth}
                  selected={workspace.selected === ticket.reference}
                  dragging={drag?.ticket.reference === ticket.reference}
                  needsReview={needsReview.has(ticket.id)}
                  unread={unreadRefs.has(ticket.reference)}
                  reminderDue={isReminderDue(ticket.reference)}
                  prAttention={pullRequestAttention.get(ticket.reference)}
                  pending={statusAction.pending.has(ticket.reference)}
                  failure={statusAction.failures[ticket.reference]}
                  emphasis={
                    activeHighlight?.kind === "prerequisite" &&
                    [
                      activeHighlight.reference,
                      activeHighlight.dependent,
                    ].includes(ticket.reference)
                  }
                  highlightDescription={
                    activeHighlight?.kind === "plan" &&
                    ticket.plan_id === activeHighlight.id
                      ? `In ${activeHighlight.name}`
                      : activeHighlight?.kind === "prerequisite" &&
                          ticket.reference === activeHighlight.reference
                        ? `Prerequisite for ${activeHighlight.dependent}`
                        : undefined
                  }
                  prerequisite={
                    activeHighlight?.kind === "prerequisite" &&
                    activeHighlight.reference === ticket.reference
                  }
                  actions={cardActions}
                  menu={menu}
                  showsOwnStatus={
                    !ownColumns || status !== ticket.project_status?.id
                  }
                />
              ));
          for (const { reference, move, at } of slots
            .map(([reference, move]) => ({
              reference,
              move,
              at: slotPlace(reference, move),
            }))
            .sort((a, b) => b.at - a.at))
            cards.splice(
              Math.min(at, cards.length),
              0,
              <Card
                variant="slot"
                key={`slot-${reference}`}
                data-board-slot=""
                aria-hidden="true"
                data-collapsing={
                  (settlingSlots.has(reference) &&
                    !statusAction.moves.has(reference)) ||
                  undefined
                }
                style={
                  {
                    height: move.height,
                    "--board-slot-height": `${move.height ?? 0}px`,
                  } as CSSProperties
                }
              />,
            );
          return (
            <ColumnMenu
              key={status}
              name={name}
              disabled={isFolded}
              {...(canAdd && {
                onAdd: () => {
                  const add =
                    boardRef.current?.querySelector<HTMLButtonElement>(
                      `[data-board-status="${status}"] [data-project-add]`,
                    );
                  if (add) onAdd(status, add);
                },
              })}
              onFold={() => {
                fold(status);
                setColumnReveal({ status, kind: "fold" });
              }}
              foldDisabled={Boolean(drag) || statusAction.pending.size > 0}
            >
              <Card variant="well" asChild>
                <m.section
                  className="board-column"
                  {...columnEnter[position]}
                  layout="position"
                  layoutDependency={foldedKey}
                  transition={{ layout: smooth }}
                  data-folded={isFolded ? "" : undefined}
                  {...columnProps}
                >
                  {isFolded ? (
                    <>
                      <Tooltip content={`Show ${name}`} side="bottom">
                        <button
                          type="button"
                          className="board-column-fold"
                          data-prerequisite={
                            foldedPrerequisite ? "" : undefined
                          }
                          aria-label={`Show ${name}, ${total ?? "unknown"} ${total === 1 ? "ticket" : "tickets"}`}
                          aria-description={
                            foldedPrerequisite
                              ? `Contains prerequisite ${foldedPrerequisite}`
                              : undefined
                          }
                          aria-expanded={false}
                          disabled={
                            Boolean(drag) || statusAction.pending.size > 0
                          }
                          onClick={() => {
                            unfold(status);
                            setColumnReveal({ status, kind: "open" });
                          }}
                        >
                          <StatusIcon status={kind} color={color} decorative />
                          <span className="board-column-fold-label">
                            {name}
                          </span>
                          <Count>{total ?? "…"}</Count>
                          {foldedPrerequisite && (
                            <span className="board-column-fold-label">
                              <Reference>{foldedPrerequisite}</Reference>
                            </span>
                          )}
                        </button>
                      </Tooltip>
                      {allowed === false && (
                        <span className="board-fold-refused">
                          Can't move here
                        </span>
                      )}
                      {items
                        .filter((ticket) =>
                          statusAction.pending.has(ticket.reference),
                        )
                        .map((ticket) => (
                          <Card
                            variant="board"
                            key={ticket.id}
                            data-board-saving=""
                            role="status"
                          >
                            <Reference>{ticket.reference}</Reference>
                            <span className="board-card-title">
                              {ticket.title}
                            </span>
                            <span>Saving…</span>
                          </Card>
                        ))}
                    </>
                  ) : (
                    <>
                      <header className="board-column-header" tabIndex={-1}>
                        <StatusIcon status={kind} color={color} />
                        <h2>{name}</h2>
                        <Count
                          className={
                            customized && allowed === false
                              ? "sr-only"
                              : undefined
                          }
                          aria-label={`${total ?? "Unknown"} matching tickets`}
                        >
                          {total ?? "…"}
                        </Count>
                        {singleStartScope && (
                          <ColumnStarts
                            projectId={oneProject?.id ?? null}
                            column={{ id: status, kind }}
                            automations={boardStarts.automations}
                            agents={boardStarts.agents}
                          />
                        )}
                        {allowed === false && (
                          // Said where the card is, while dragging over refusal.
                          <span className="board-column-refused">
                            Can't move here
                          </span>
                        )}
                        <span className="board-column-actions">
                          <IconButton
                            label={`Fold ${name}`}
                            disabled={
                              Boolean(drag) || statusAction.pending.size > 0
                            }
                            onClick={() => {
                              fold(status);
                              setColumnReveal({ status, kind: "fold" });
                            }}
                          >
                            <DesktopIcon name="ChevronsLeftRight" />
                          </IconButton>
                          {canAdd && (
                            <IconButton
                              label={`Add ${name} ticket`}
                              data-project-add=""
                              onClick={(event) =>
                                onAdd(status, event.currentTarget)
                              }
                            >
                              <DesktopIcon name="Plus" />
                            </IconButton>
                          )}
                        </span>
                      </header>
                      <div className="board-column-body" aria-busy={loading}>
                        {error && (
                          <div className="board-read-error" role="status">
                            <span>
                              {total === null
                                ? `Couldn’t load ${name}.`
                                : "Can’t refresh. Showing the saved tickets."}
                            </span>
                            <Button
                              variant="outline"
                              size="sm"
                              onClick={() =>
                                void (
                                  workspace.board.retryFailed?.() ??
                                  workspace.refresh({ reportFailure: true })
                                )
                              }
                            >
                              Retry
                            </Button>
                          </div>
                        )}
                        {cards}
                        {loading && total === null && waitingColumns && (
                          <BoardColumnSkeleton status={kind} />
                        )}
                        {!loading &&
                          !error &&
                          total !== null &&
                          items.length === 0 && (
                            // One muted line; the header holds Add (BD-06).
                            <p className="board-column-note">
                              {
                                emptyCopy(
                                  narrowed
                                    ? "board-column-filtered"
                                    : "board-column",
                                ).title
                              }
                            </p>
                          )}
                        {column.hasNextPage && (
                          <Pager
                            {...(workspace.board.countsCurrent &&
                              column.current &&
                              total !== null &&
                              total > items.length && {
                                more: Math.min(
                                  BOARD_PAGE,
                                  total - items.length,
                                ),
                              })}
                            noun={name}
                            loading={column.paging}
                            onMore={() => {
                              arriving.current = {
                                status,
                                from: items.length,
                                focused:
                                  document.activeElement?.closest(
                                    '[data-slot="pager"]',
                                  ) != null,
                              };
                              void workspace.board.loadMore(status);
                            }}
                          />
                        )}
                      </div>
                    </>
                  )}
                </m.section>
              </Card>
            </ColumnMenu>
          );
        })}
      </div>
      {drag && (
        <>
          <Card
            ref={preview}
            variant="lift"
            data-board-drag-preview=""
            data-board-drag-reference={drag.ticket.reference}
            aria-hidden="true"
            inert
            style={
              {
                // Later moves set these directly (useBoardDrag), without a render.
                "--drag-x": `${drag.x - drag.offsetX}px`,
                "--drag-y": `${drag.y - drag.offsetY}px`,
                width: drag.width,
              } as CSSProperties
            }
          >
            <BoardCard
              copy
              ticket={drag.ticket}
              fieldDisplay={cardFieldsFor(drag.ticket)}
              agents={agentsFor(drag.ticket)}
              {...scope}
              smooth={smooth}
              selected={false}
              dragging={false}
              needsReview={needsReview.has(drag.ticket.id)}
              unread={unreadRefs.has(drag.ticket.reference)}
              reminderDue={isReminderDue(drag.ticket.reference)}
              prAttention={pullRequestAttention.get(drag.ticket.reference)}
              pending={false}
              failure={undefined}
              actions={previewActions}
              showsOwnStatus={
                !ownColumns ||
                source.columnOf(drag.ticket) !== drag.ticket.project_status?.id
              }
              becomes={becomes}
            />
          </Card>
          <p className="sr-only" role="status">
            {drag.target
              ? `Drop to change status to ${becomes ?? columnById(source, drag.target).name}.`
              : "Drag to an allowed status column. Escape cancels."}
          </p>
        </>
      )}
      <MoveWatch
        columns={workspace.board.columns}
        holding={Boolean(drag)}
        board={boardRef}
        onFlights={addFlights}
        onEntering={enter}
      />
      {flights.map((flight) => {
        const ticket = boardTickets.find(
          (item) => item.reference === flight.reference,
        );
        return (
          ticket && (
            <FlightCard key={flight.serial} flight={flight} onLand={land}>
              <Card variant={flight.kind === "drop" ? "lift" : "board"}>
                <BoardCard
                  copy
                  ticket={ticket}
                  fieldDisplay={cardFieldsFor(ticket)}
                  agents={agentsFor(ticket)}
                  {...scope}
                  smooth={smooth}
                  selected={false}
                  dragging={false}
                  needsReview={needsReview.has(ticket.id)}
                  unread={unreadRefs.has(ticket.reference)}
                  reminderDue={isReminderDue(ticket.reference)}
                  prAttention={pullRequestAttention.get(ticket.reference)}
                  pending={statusAction.pending.has(ticket.reference)}
                  failure={statusAction.failures[ticket.reference]}
                  actions={previewActions}
                  showsOwnStatus={
                    !ownColumns ||
                    source.columnOf(ticket) !== ticket.project_status?.id
                  }
                />
              </Card>
            </FlightCard>
          )
        );
      })}
      {/* Only while something narrows the columns (BD-04). */}
      {narrowed && (
        <p className="board-summary">Counts reflect current filters.</p>
      )}
    </BoardMarkers>
  );
}

function ContextIcon({ kind }: { kind: RowContextKind }) {
  if (kind === "duplicate")
    return <StatusIcon status="Duplicate" size={12} decorative />;
  if (kind === "subticket")
    return <DesktopIcon name="CornerDownRight" size={13} />;
  return kind === "plan" ? (
    <DesktopIcon name="Layers" size={13} />
  ) : (
    <DesktopIcon name="Folder" size={13} />
  );
}

/**
 * One card: [status icon] Reference · source pill, the title in up to three
 * lines, then the row's line two (Blocked, one context item, tags). The
 * status trigger appears on hover or focus; pending and failure live on the
 * card itself.
 */
type CardActions = {
  pointerDown: (
    event: React.PointerEvent<HTMLButtonElement>,
    ticket: BrowseTicket,
  ) => void;
  click: (
    event: React.MouseEvent<HTMLButtonElement>,
    reference: string,
  ) => void;
  choose: (ticket: BrowseTicket, status: BoardColumnSpec) => void;
  retry: (reference: string) => void;
  highlight: (input: HighlightInput, target: BoardHighlight | null) => void;
  /** Opens the ticket from its menu's Open row. */
  openTicket: (reference: string) => void;
};
/** The drag preview is a picture of the card: it does nothing. */
const previewActions: CardActions = {
  pointerDown: () => {},
  click: () => {},
  choose: () => {},
  retry: () => {},
  openTicket: () => {},
  highlight: () => {},
};

/**
 * A Board column's right-click menu: wraps the column (its header and empty
 * space) with the column's own two actions. Cards inside open their own menu.
 */
function ColumnMenu({
  name,
  onAdd,
  onFold,
  foldDisabled,
  disabled = false,
  children,
}: {
  name: string;
  onAdd?: () => void;
  onFold?: () => void;
  foldDisabled: boolean;
  disabled?: boolean;
  children: React.ReactElement;
}) {
  return (
    <ContextMenuTarget
      label={`${name} column actions`}
      ring="card"
      selected
      disabled={disabled || (!onAdd && !onFold)}
      menu={() => (
        <ColumnActions
          name={name}
          {...(onAdd && { onAdd })}
          {...(onFold && { onFold })}
          foldDisabled={foldDisabled}
        />
      )}
    >
      {children}
    </ContextMenuTarget>
  );
}

function ColumnActions({
  name,
  onAdd,
  onFold,
  foldDisabled,
}: {
  name: string;
  onAdd?: () => void;
  onFold?: () => void;
  foldDisabled: boolean;
}) {
  const { Item } = useMenuParts();
  return (
    <>
      {onAdd && (
        <Item onSelect={onAdd}>
          <DesktopIcon name="SquarePen" />
          Add {name} ticket…
        </Item>
      )}
      {onFold && (
        <Item disabled={foldDisabled} onSelect={onFold}>
          <DesktopIcon name="ChevronsLeftRight" />
          Fold {name}
        </Item>
      )}
    </>
  );
}

/**
 * The card's button, with its right-click menu when it has one. A component of
 * its own so the Tooltip around it can pass its ref and handlers through.
 */
function CardButton({
  card,
  ...props
}: React.ComponentProps<typeof Button> & {
  card:
    | {
        ticket: BrowseTicket;
        menu: { projects: Project[]; plans: PlanChoice[] };
        open: boolean;
        onOpen: () => void;
        onChooseStatus: (status: BoardColumnSpec) => void;
      }
    | undefined;
}) {
  if (!card) return <Button {...props} />;
  return (
    <TicketContextTarget
      ticket={card.ticket}
      projects={card.menu.projects}
      plans={card.menu.plans}
      open={card.open}
      ring="card"
      onOpen={card.onOpen}
      onChooseStatus={card.onChooseStatus}
    >
      <Button {...props} />
    </TicketContextTarget>
  );
}

const BoardCard = memo(function BoardCard({
  ticket,
  fieldDisplay: { fields, agentOnCards },
  agents,
  showPlan,
  showProject,
  plans,
  projects,
  workspaceStatuses,
  smooth,
  selected,
  dragging,
  needsReview,
  unread,
  reminderDue,
  prAttention,
  pending,
  failure,
  actions,
  menu,
  copy = false,
  place,
  fresh = false,
  flying = false,
  arrival,
  highlightDescription,
  emphasis,
  prerequisite,
  showsOwnStatus = false,
  becomes,
}: Omit<Parameters<typeof rowContextItem>[1], "projects"> & {
  projects: Project[];
  workspaceStatuses: readonly ProjectStatusColumn[];
  /** Columns are kinds: the card says the Project's own word when it differs. */
  showsOwnStatus?: boolean;
  /** Held over another column: the status a drop sets in its Project. */
  becomes?: string | undefined;
  ticket: BrowseTicket;
  fieldDisplay: CardFieldDisplay;
  agents: readonly TicketAgent[] | undefined;
  /** The smooth spring the board read for this render. */
  smooth: ReturnType<typeof spring>;
  selected: boolean;
  dragging: boolean;
  needsReview: boolean;
  unread: boolean;
  reminderDue: boolean;
  prAttention: PullRequestAttention | undefined;
  /** Its status change is saving. */
  pending: boolean;
  failure: TicketWorkspace["statusAction"]["failures"][string] | undefined;
  actions: CardActions;
  /** Gives the card its right-click menu; absent on a picture of the card. */
  menu?: { projects: Project[]; plans: PlanChoice[] } | undefined;
  /** A picture of the card in the air (the drag, a flight): it stays still. */
  copy?: boolean;
  /** Where the card sits (column and place in it); glides when it changes. */
  place?: string;
  /** The card is news: it opens its space and fades up. */
  fresh?: boolean;
  /** Its copy is in the air; this card waits unseen where it lands. */
  flying?: boolean;
  /** Counts each time the card lands, to play the arrival fill. */
  arrival?: number | undefined;
  highlightDescription?: string | undefined;
  /** One end of the blocker being traced; the other cards recede. */
  emphasis?: boolean | undefined;
  /** It clears the blocker being traced. */
  prerequisite?: boolean;
}) {
  // How a card that arrived enters, fixed when it mounts. No motion means no
  // entrance: a card is never left collapsed for a frame.
  const [entrance] = useState(() =>
    fresh && !copy && smooth.duration > 0 ? cardEntrance(smooth) : null,
  );
  const [entered, setEntered] = useState(false);
  const due = reminderDue;
  // Read the full attention context only when no host digest is supplied.
  const chats =
    agents === undefined
      ? use(InboxAttentionContext)?.chats.filter((chat) =>
          chat.tickets.some((item) => item.reference === ticket.reference),
        )
      : undefined;
  const workers = liveTicketAgents(agents);
  const requests = ticketAgentRequests(workers);
  const chat =
    chats?.find((item) => linkedTicketSignal(item) === "approval") ??
    chats?.find((item) => linkedTicketSignal(item) === "question") ??
    chats?.find((item) => linkedTicketSignal(item) === "working");
  const editingHarness = useEditingHarness();
  const editingAgent = progressSummary(ticket)?.editing_agent;
  const harness = chat?.harness_id ?? editingHarness(editingAgent);
  const live = linkedTicketSignal(chat);
  const source = externalSource(ticket);
  const pullRequestFlag =
    !needsReview && !source?.unavailable && !live && !workers.length
      ? prAttention
      : undefined;
  const agentState =
    live === "approval" || live === "question"
      ? requestLabel(live)
      : live === "working" && chat
        ? `${chat.harness_name} is working`
        : !pullRequestFlag && readyForReview(ticket)
          ? "Ready for review"
          : "";
  const state = readiness(ticket);
  const { tagsFor, primaryHasIcons, typeDescriptions, workflows } =
    useContext(BoardMarkers);
  const cardChoices = () =>
    ticketStatusOptions(ticket, projects, workspaceStatuses, workflows);
  const own = showsOwnStatus ? ticket.project_status?.name : undefined;
  const ownStatus = own && (becomes || own !== ticket.status) ? own : undefined;
  const cover = "cover_image" in ticket ? ticket.cover_image : null;
  const [looking, setLooking] = useState(false);
  const [statusMenuMounted, setStatusMenuMounted] = useState(false);
  const [statusMenuOpen, setStatusMenuOpen] = useState(false);
  const tags = useMemo(() => tagsFor(ticket.tags), [tagsFor, ticket.tags]);
  const primary = tags[0]?.primary ? tags[0] : undefined;
  const describedPrimary =
    !copy && primary && !primary.icon && primary.description ? primary : null;
  const tagDescription =
    !primary?.icon && primary?.description
      ? `${ticketTagLabel(primary)}. ${primary.description}`
      : undefined;
  const footerTags = useMemo(
    () => (primary ? tags.slice(1) : tags),
    [primary, tags],
  );
  const context = rowContextItem(ticket, {
    showPlan,
    showProject,
    plans,
    projects,
  });
  const blocker =
    !copy && state.kind === "blocked" && !state.trashed
      ? {
          kind: "prerequisite" as const,
          reference: state.by,
          dependent: ticket.reference,
        }
      : null;
  const plan =
    !copy && context?.kind === "plan" && ticket.plan_id
      ? { kind: "plan" as const, id: ticket.plan_id, name: context.label }
      : null;
  // Several tags take a row of their own under the context.
  const manyTags = footerTags.length > 1;
  const footerContext = useRef<HTMLSpanElement>(null);
  const saving = pending && (
    <span className="board-card-pending" role="status">
      <Spinner size={12} aria-hidden="true" />
      Saving…
    </span>
  );
  return (
    <TakesItsInitial>
      <m.div
        className="board-card-container"
        data-ticket-reference={ticket.reference}
        data-emphasis={emphasis || undefined}
        data-prerequisite={prerequisite || undefined}
        data-dragging={dragging || undefined}
        data-flying={flying || undefined}
        aria-busy={pending}
        data-failed={failure ? "" : undefined}
        // Cards around a move make room by gliding; layout is measured only
        // when the card's place changes.
        layout={copy ? false : "position"}
        layoutDependency={place}
        transition={{ layout: smooth }}
        initial={entrance ? entrance.from : false}
        animate={entrance ? entrance.to : EMPTY_ANIMATE}
        onAnimationComplete={() => setEntered(true)}
      >
        <Tooltip
          content={
            copy || !workers.length ? null : (
              <span className="whitespace-pre-line">
                {ticketAgentDetails(workers, requests)}
              </span>
            )
          }
          disabled={dragging}
        >
          <CardButton
            variant="card"
            size="card"
            card={
              !copy && menu
                ? {
                    ticket,
                    menu,
                    open: selected,
                    onOpen: () => actions.openTicket(ticket.reference),
                    onChooseStatus: (status) => actions.choose(ticket, status),
                  }
                : undefined
            }
            data-board-reference={ticket.reference}
            aria-pressed={selected}
            aria-description={
              [
                tagDescription,
                pullRequestFlag?.description,
                highlightDescription,
              ]
                .filter(Boolean)
                .join(" ") || undefined
            }
            // Leaving always clears: the blocker may go while the card is
            // under the pointer or focused.
            onPointerEnter={(event: React.PointerEvent) => {
              if (blocker && event.pointerType !== "touch")
                actions.highlight("pointer", blocker);
            }}
            onPointerLeave={() => actions.highlight("pointer", null)}
            onFocus={() => {
              if (blocker) actions.highlight("focus", blocker);
            }}
            onBlur={() => actions.highlight("focus", null)}
            onPointerDown={(event) => actions.pointerDown(event, ticket)}
            onDragStart={(event) => event.preventDefault()}
            aria-keyshortcuts={[
              ariaKeyShortcuts("board-move"),
              cover && ariaKeyShortcuts("board-quick-look"),
            ]
              .filter(Boolean)
              .join(" ")}
            {...(cover &&
              !copy && {
                onKeyDown: (event: React.KeyboardEvent) => {
                  if (
                    !matchesShortcut(event, "board-quick-look") ||
                    event.target !== event.currentTarget
                  )
                    return;
                  event.preventDefault();
                  setLooking(true);
                },
              })}
            onClick={(event) => actions.click(event, ticket.reference)}
          >
            <Arrival {...arrivedAt(arrival, entrance && entered)} />
            {failure && (
              <span className="sr-only">
                {statusWord(ticket)} {ticket.reference}
              </span>
            )}
            <span
              className="board-card-top"
              data-tag-disclosure={!!describedPrimary || undefined}
            >
              {ownStatus ? (
                <span className="board-card-identity">
                  <Reference>{ticket.reference}</Reference>{" "}
                  <span className="sr-only">{ticket.status}</span>{" "}
                  <span className="board-card-own">
                    {ownStatus}
                    {becomes && (
                      <>
                        {" → "}
                        <b>{becomes}</b>
                      </>
                    )}
                  </span>
                </span>
              ) : (
                <>
                  <Reference>{ticket.reference}</Reference>{" "}
                  <span className="sr-only">
                    {ticket.project_status?.name ?? ticket.status}
                  </span>
                </>
              )}
              {primary?.icon || (!primary && primaryHasIcons && !ownStatus) ? (
                <span aria-hidden className="ticket-tag-icon-slot" />
              ) : (
                primary && (
                  <TicketTagPill
                    tag={primary}
                    disclosure={copy || describedPrimary ? "none" : "hover"}
                  />
                )
              )}
              {ticket.ticket_type && (
                <span className="sr-only">{ticket.ticket_type.name}</span>
              )}
              <SourcePill ticket={ticket} />
              {saving}
            </span>{" "}
            <Tooltip content={ticket.title} overflowOnly>
              <span className="board-card-title">{ticket.title}</span>
            </Tooltip>{" "}
            <span className="board-card-meta">
              {unread && (
                <span className="board-card-state">
                  <StatusDot tone="unread" size={6} />
                  New update
                </span>
              )}
              {workers.length ? (
                <TicketAgentSignal agents={workers} requests={requests} />
              ) : (
                agentState && (
                  <span className="board-card-state">
                    {harness && (
                      <HarnessMark
                        harness={harness}
                        name={chat?.harness_name ?? editingAgent ?? "Harness"}
                      />
                    )}
                    {live === "working" ? (
                      <Spinner size={12} aria-hidden="true" />
                    ) : (
                      live && <StatusDot tone="attention" size={6} />
                    )}
                    {agentState}
                  </span>
                )
              )}
              {needsReview ? (
                <span className="board-card-state">
                  <StatusDot tone="attention" size={6} />
                  Needs review
                </span>
              ) : source?.unavailable ? (
                <span className="board-card-state">
                  <StatusDot tone="attention" size={6} />
                  Source unavailable
                </span>
              ) : pullRequestFlag ? (
                <span className="board-card-state">
                  <PullRequestAttentionFlag
                    attention={pullRequestFlag}
                    labelClassName="truncate"
                  />
                </span>
              ) : (
                // Ready is the column's norm; only Blocked is news (list R-10).
                state.kind === "blocked" && (
                  <span className="board-card-state">
                    <StatusDot tone="blocked" size={6} />
                    {blockedLabel(state)}
                  </span>
                )
              )}
              {due && !pullRequestFlag && (
                <span className="board-card-state">
                  <DesktopIcon name="AlarmClock" />
                  Reminder due
                </span>
              )}
            </span>
            <CardFields fields={fields} ticket={ticket} />
            {cover && <BoardCardMedia image={cover} />}
            {cover && copy && (
              <span className="board-card-look" aria-hidden="true">
                <BoardCardCaption image={cover} />
              </span>
            )}
            <span
              className="board-card-footer"
              data-tags={footerTags.length > 0 || undefined}
            >
              {context ? (
                <span
                  className="board-card-context"
                  data-plan-placeholder={!!plan || undefined}
                  aria-hidden={!!plan || undefined}
                  ref={footerContext}
                >
                  <ContextIcon kind={context.kind} />
                  <span>{context.label}</span>
                </span>
              ) : (
                !ticket.project_id && (
                  <span className="board-card-context" ref={footerContext}>
                    <DesktopIcon name="Folder" size={13} />{" "}
                    <span>No project</span>
                  </span>
                )
              )}
            </span>
          </CardButton>
        </Tooltip>
        {highlightDescription && (
          <span
            className={`board-card-highlight rounded-(--radius-card) ${highlightOutline}`}
            aria-hidden
          />
        )}
        {describedPrimary && (
          <span className="board-card-top board-card-tag-disclosure">
            <Reference aria-hidden>{ticket.reference}</Reference>
            <TicketTagPill tag={describedPrimary} disclosure="focus" />
            <SourcePill ticket={ticket} />
            {saving}
          </span>
        )}
        {primary?.icon && (
          <span className="board-card-primary-icon ticket-primary-icon">
            <Reference aria-hidden data-tag-reference={ticket.reference} />
            <TicketTagPill
              tag={primary}
              iconSurface="board"
              disclosure={copy ? "none" : "focus"}
            />
          </span>
        )}
        {ticket.ticket_type && (
          <span className="board-card-type">
            <TicketTypeDisclosure
              type={ticket.ticket_type}
              description={typeDescriptions.get(ticket.ticket_type.id)}
              decorative={copy}
            />
          </span>
        )}
        {ticket.assigned_agent && agentOnCards && (
          <Tooltip
            content={
              ticket.assigned_agent.available
                ? assignedName(ticket.assigned_agent)
                : `${assignedName(ticket.assigned_agent)} is unavailable`
            }
          >
            <span
              className="board-card-agent"
              // The face lies over the card, so a click on it is a click on the card.
              onClick={(event) =>
                event.currentTarget.parentElement
                  ?.querySelector("button")
                  ?.click()
              }
            >
              <AssignedFace agent={ticket.assigned_agent} size={20} />
              <span className="sr-only">
                {assignedName(ticket.assigned_agent)}
              </span>
            </span>
          </Tooltip>
        )}
        {footerTags.length > 0 && (
          <span className="board-card-tags" data-multi={manyTags || undefined}>
            <RowTags
              tags={footerTags}
              interactive={!copy}
              {...(!manyTags && { beside: footerContext })}
              iconSurface="board"
            />
          </span>
        )}
        {plan && (
          <span className="board-card-context board-card-plan">
            <Button
              variant="ghost"
              size="compact-caption"
              aria-label={`Highlight ${plan.name} tickets`}
              onPointerEnter={(event) => {
                if (event.pointerType !== "touch")
                  actions.highlight("pointer", plan);
              }}
              onPointerLeave={() => actions.highlight("pointer", null)}
              onFocus={() => actions.highlight("focus", plan)}
              onBlur={() => actions.highlight("focus", null)}
              onClick={() => actions.highlight("focus", plan)}
            >
              <ContextIcon kind="plan" />
              <span>{plan.name}</span>
            </Button>
          </span>
        )}
        {cover && !copy && (
          <Tooltip
            content={`Quick Look (${shortcutLabel("board-quick-look")})`}
          >
            <button
              type="button"
              className="board-card-look"
              aria-label={`Quick Look for ${ticket.reference}, ${cover.image_count} ${cover.image_count === 1 ? "file" : "files"}`}
              aria-haspopup="dialog"
              onClick={() => setLooking(true)}
            >
              <BoardCardCaption image={cover} />
              <span className="board-card-expand" aria-hidden="true">
                <DesktopIcon name="ArrowUpRight" size={16} />
              </span>
            </button>
          </Tooltip>
        )}
        {cover && looking && (
          <BoardQuickLook
            ticket={ticket}
            cover={cover}
            onClose={() => setLooking(false)}
            onOpenTicket={actions.openTicket}
          />
        )}
        <span className="board-card-status">
          {statusMenuMounted ? (
            <DropdownMenu
              open={statusMenuOpen}
              onOpenChange={setStatusMenuOpen}
            >
              <DropdownMenuTrigger asChild disabled={ticket.trashed || pending}>
                <IconButton
                  variant="ghost"
                  size="icon-card"
                  data-board-status-reference={ticket.reference}
                  label={`Change status of ${ticket.reference}, current status: ${statusWord(ticket)}`}
                  tooltipSide="top"
                  shortcut={shortcutLabel("ticket-status")}
                  aria-keyshortcuts={ariaKeyShortcuts("ticket-status")}
                  disabled={ticket.trashed || pending}
                >
                  <StatusIcon
                    status={ticket.status}
                    own={ticket.project_status}
                    size={14}
                    decorative
                  />
                </IconButton>
              </DropdownMenuTrigger>
              <DropdownMenuContent
                align="end"
                data-board-status-menu=""
                data-menu-inset="tight"
                aria-label={`Change status of ${ticket.reference}`}
              >
                <DropdownMenuLabel>Status</DropdownMenuLabel>
                <DropdownMenuRadioGroup
                  value={ticket.project_status?.id ?? ticket.status}
                  onValueChange={(id) => {
                    const choice = cardChoices().find((item) => item.id === id);
                    if (choice) actions.choose(ticket, choice);
                  }}
                >
                  {cardChoices().map((choice) => (
                    <DropdownMenuRadioItem
                      key={choice.id}
                      value={choice.id}
                      disabled={
                        choice.kind !== ticket.status &&
                        !ticketStatusChoices(ticket).includes(choice.kind)
                      }
                    >
                      <StatusIcon
                        status={choice.kind}
                        color={choice.color}
                        decorative
                      />
                      {choice.name}
                    </DropdownMenuRadioItem>
                  ))}
                </DropdownMenuRadioGroup>
                {source && (
                  <>
                    <DropdownMenuSeparator />
                    <p className="status-menu-caption">
                      Status choices follow {source.provider_name}.
                    </p>
                  </>
                )}
              </DropdownMenuContent>
            </DropdownMenu>
          ) : (
            <IconButton
              variant="ghost"
              size="icon-card"
              data-board-status-reference={ticket.reference}
              data-state="closed"
              aria-haspopup="menu"
              aria-expanded={false}
              label={`Change status of ${ticket.reference}, current status: ${statusWord(ticket)}`}
              tooltipSide="top"
              shortcut={shortcutLabel("ticket-status")}
              aria-keyshortcuts={ariaKeyShortcuts("ticket-status")}
              disabled={ticket.trashed || pending}
              onPointerDown={(event) => {
                if (
                  ticket.trashed ||
                  pending ||
                  event.button !== 0 ||
                  event.ctrlKey
                )
                  return;
                event.preventDefault();
                setStatusMenuMounted(true);
                setStatusMenuOpen(true);
              }}
              onClick={() => {
                if (ticket.trashed || pending) return;
                setStatusMenuMounted(true);
                setStatusMenuOpen(true);
              }}
              onKeyDown={(event) => {
                if (
                  ticket.trashed ||
                  pending ||
                  (event.key !== "Enter" &&
                    event.key !== " " &&
                    event.key !== "ArrowDown")
                )
                  return;
                event.preventDefault();
                setStatusMenuMounted(true);
                setStatusMenuOpen(true);
              }}
            >
              <StatusIcon
                status={ticket.status}
                own={ticket.project_status}
                size={14}
                decorative
              />
            </IconButton>
          )}
        </span>
        {failure && (
          <div className="board-card-failure">
            <FailureCaption
              failure={failure}
              retryLabel={`Retry status change for ${ticket.reference}`}
              detailsVariant="popover"
              detailsIconOnly
              onRetry={() => actions.retry(ticket.reference)}
            />
          </div>
        )}
      </m.div>
    </TakesItsInitial>
  );
});

function BoardCardMedia({ image }: { image: CoverImage }) {
  const file = useMemo(() => coverAttachment(image), [image]);
  const { ref, still } = useNearStill(file, "picture");
  const picture = still?.kind === "image" ? still : null;
  return (
    <span
      ref={ref}
      className="board-card-media"
      data-loaded={picture?.loaded || undefined}
      aria-hidden="true"
    >
      {!picture?.loaded && <DesktopIcon name="Image" size={16} />}
      {picture && (
        <img
          key={picture.url}
          src={picture.url}
          hidden={!picture.loaded}
          alt=""
          draggable={false}
          onLoad={picture.onLoad}
          onError={picture.onError}
        />
      )}
    </span>
  );
}

/** The file name, cut in the middle, and how many pictures the ticket has. */
function BoardCardCaption({ image }: { image: CoverImage }) {
  const tail =
    image.display_name.length > 24 ? image.display_name.length - 9 : 0;
  return (
    <>
      <DesktopIcon name="Image" size={14} />
      <span className="board-card-media-name">
        {tail > 0 && <span>{image.display_name.slice(0, tail)}</span>}
        <span>{image.display_name.slice(tail)}</span>
      </span>
      <span className="board-card-media-count">
        {image.image_count}
        {image.image_count === 1 ? " image" : " images"}
      </span>
    </>
  );
}

/** The arrival fill plays after a flight lands, or after an entrance. */
function arrivedAt(landed: number | undefined, entered: boolean | null) {
  const at = landed ?? (entered ? 1 : undefined);
  return at === undefined ? {} : { at };
}

/**
 * A card that arrived opens its space, then fades up from a soft blur. The
 * space is its height; the column's 6px gap closes with it, so the cards around
 * move apart only as it opens.
 */
function cardEntrance(grow: ReturnType<typeof spring>) {
  return {
    from: {
      opacity: 0,
      y: rise("row"),
      filter: `blur(${blur("in")}px)`,
      height: 0,
      marginBottom: -6,
      overflow: "hidden",
    },
    to: {
      opacity: 1,
      y: 0,
      filter: "blur(0px)",
      height: "auto",
      marginBottom: 0,
      transition: {
        default: enterTransition(),
        y: grow,
        height: grow,
        marginBottom: grow,
      },
      transitionEnd: { overflow: "visible", filter: "none" },
    },
  };
}
