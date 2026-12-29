import { MainObjectOpeners } from "@/features/artifacts/chat/MainObjectOpeners";
import { useInboxTriage, triageId } from "./inbox-triage-context";
import {
  BesideTicket,
  OpenTicketBeside,
  TicketNavigation,
} from "@/features/tickets/navigation";
import { useBackLayer } from "@/lib/back-layers";
import { useSteady } from "@/lib/steady";
import { StatusLineRegion } from "@/components/ui/status-line";
import { LazyTicketDetails } from "@/features/tickets/LazyTicketDetails";
import {
  Suspense,
  lazy,
  useCallback,
  useContext,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from "react";

const ChatDetail = lazy(() =>
  import("@/features/chats/ChatDetail").then((module) => ({
    default: module.ChatDetail,
  })),
);
import {
  useDefaultLayout,
  useGroupRef,
  usePanelRef,
  type Layout,
} from "react-resizable-panels";
import {
  ResizableHandle,
  ResizablePanel,
  ResizablePanelGroup,
} from "@/components/ui/resizable";
import { cn } from "cn";
import { setPreference, usePreferences } from "@/lib/preferences";
import { AttachmentOpenInPane } from "@/features/attachments/attachment-place";
import { PlanNavigation } from "@/features/documents/navigation";
import { lazyView } from "@/app/lazy-view";
import { PlanEmptyState } from "@/features/plans/PlanEmptyState";
import { PlanHeader, type PlanMode } from "@/features/plans/PlanHeader";
import { usePlanHeaderState } from "@/features/plans/usePlanHeaderState";
import { PlanSideContext } from "@/features/discussions/plan-side";
import type { PlanOverviewPane } from "@/features/plans/PlanOverview";

const PlanDetailsSidebar = lazyView(() =>
  import("@/features/plans/PlanDetailsSidebar").then(
    (module) => module.PlanDetailsSidebar,
  ),
);
const PlanFlow = lazyView(() =>
  import("@/features/plans/PlanFlow").then((module) => module.PlanFlow),
);
const PlanOverview = lazyView(() =>
  import("@/features/plans/PlanOverview").then((module) => module.PlanOverview),
);
import { usePlanLastLook } from "@/features/plans/plan-last-look";
import { overviewWork as projectOverviewWork } from "@/features/plans/plan-overview-work";
import {
  DETAILS_COLUMN_WIDTH,
  MIN_MAIN_WIDTH,
  clampTabsPanelWidth,
  mainObjectKey,
} from "@/features/tabs/tabs-storage";
import { MainObjectDetailsPopover } from "@/features/tabs/MainObjectWorkspace";
import { LazyMainObjectTabsPanel } from "@/features/tabs/LazyMainObjectTabsPanel";
import {
  MainObjectDocumentNavigationProvider,
  openDocumentInMainObjectTab,
  useActiveTabDocumentId,
  type MainObjectDocumentOpener,
} from "@/features/tabs/document-tab-opener";
import {
  MainObjectOwnerKeyContext,
  type RecordClickOptions,
} from "@/features/tabs/record-tab-navigation";
import { openBrowserTab } from "@/features/tabs/open-browser-tab";
import { useContainerWidth } from "@/features/tabs/use-container-width";
import { useMainObjectDetailsState } from "@/features/tabs/use-main-object-details-state";
import {
  useMainObjectPanelState,
  useMainObjectTabs,
  type MainObjectAttachmentOpener,
} from "@/features/tabs/main-object-tabs-context";
import { WebLinkNavigationProvider } from "@/features/tabs/web-link-routing";
import { useRecordTabsLayout } from "@/features/tabs/use-record-tabs-layout";
import { useNarrowPane } from "@/features/tickets/useNarrowPane";
import { setLayoutWhenReady } from "@/features/tickets/set-layout-when-ready";
import {
  usePaneMotion,
  type PaneMode,
} from "@/features/tickets/use-pane-motion";
import { usePaneWidths } from "@/features/tickets/use-pane-widths";
import "@/features/tickets/ticket-pane-motion.css";
import { ReadingPlaceContext } from "@/features/tickets/reading-place";
import {
  applyBoardScroll,
  isBoardColumnUnavailable,
} from "@/features/tickets/ticket-board-scroll";
import {
  markProgrammaticScroll,
  watchManualScroll,
} from "@/features/tickets/reveal-after-layout";
import { usePlanView } from "@/features/plans/usePlanView";
import { TicketDetailPane } from "@/features/tickets/TicketDetailPane";
import { useFiltersMenu } from "@/features/tickets/filters-menu";
import {
  PlanListControls,
  TicketListPane,
} from "@/features/tickets/TicketListPane";
import type { BulkEdit } from "@/features/tickets/useBulkEdit";
import type { TicketWorkspace } from "@/features/tickets/useTicketWorkspace";
import { Visibility } from "@/lib/workspace-reads";

const DETAIL_PANEL_STYLE = {
  display: "flex",
  flexDirection: "column",
  overflow: "clip",
} as const;
/** Split mode is measured on the content panel; below 880px the ticket replaces its list. */
const STACK_MIN_WIDTH = 880;
/** The width that fits the list and two tickets (300 + 2 x 440); narrower, the list steps aside. */
const BESIDE_THREE_MIN_WIDTH = 1180;
const BOARD_SPLIT: Layout = { list: 44, detail: 56 };
const NOOP_SUBSCRIBE = () => () => {};
const NULL_TAB_SNAPSHOT = () => null;

/**
 * Sets a layout once the group holds exactly its panels. A panel that has just
 * mounted or unmounted (Open beside's pane) registers with the group a frame
 * later, and the library throws on a layout that names a different set, which
 * would take the whole window down. Returns a cancel for effect cleanup.
 */
/** The list pane's starting width in px, by split; a Plan's holds its folded header (DESIGN.md section 10). */
const LIST_WIDTH = { inbox: 392, plan: 400, list: 360, board: 360 } as const;

/**
 * Arranges the list and detail panes and the split, expanded, and narrow
 * modes between them, including where focus lands when the mode changes.
 */
export function TicketWorkspaceView({
  workspace,
  bulk,
  fullWidthRequest = 0,
  wayBack,
  hidden,
  coldStartSkeleton,
  holdColdSkeleton,
  onColdStartSkeletonDone,
  inboxTarget,
  onCreate,
  inbox,
  inboxBesideRecord,
  inboxBesideChat,
  onCloseInboxBeside,
  projectNotice,
}: {
  workspace: TicketWorkspace;
  bulk: BulkEdit;
  fullWidthRequest?: number;
  /** Where Back goes when a ticket was opened full width from another place (a Chat's tab, a Plan). */
  wayBack?: { name: string; back: () => void } | undefined;
  hidden: boolean;
  /** True when booted from a static Frame 1 skeleton shell before initial tickets settle. */
  coldStartSkeleton?: boolean;
  /** Keeps cold-start skeletons waiting while initial workspace-info classification settles. */
  holdColdSkeleton?: boolean;
  /** Clears the one-shot cold-start skeleton flag once initial load or navigation settles. */
  onColdStartSkeletonDone?: () => void;
  inboxTarget: { reference: string; id: string; key: number } | null;
  onCreate: (trigger: HTMLButtonElement, status?: string) => void;
  /**
   * The Inbox, when it is the view: it takes the list pane's place and opens
   * entries in the detail pane beside it, a triage split (S6).
   */
  inbox?: ReactNode;
  /** Ticket open beside an Inbox Chat when the window history owns it. */
  inboxBesideRecord?: string | null;
  /** Chat id the Inbox beside-ticket belongs to, when present. */
  inboxBesideChat?: string | null;
  /** Called when the Inbox beside-ticket closes so history collapses the step. */
  onCloseInboxBeside?: () => void;
  projectNotice?: ReactNode;
}) {
  const { selected, setSelected, clearMention, expanded, setExpanded } =
    workspace;
  const inboxMode = Boolean(inbox);
  const triage = useInboxTriage();
  const displayedSelection =
    selected ??
    (inboxMode && triage?.selection ? triageId(triage.selection) : null);
  // The detail beside the Inbox belongs to the Inbox's list. Entering it starts
  // without an open ticket; leaving it brings back the ticket the scope had open.
  const wasInbox = useRef(inboxMode);
  const { enterInbox, recallOpenTicket } = workspace;
  useLayoutEffect(() => {
    if (wasInbox.current === inboxMode) return;
    wasInbox.current = inboxMode;
    if (!inboxMode) recallOpenTicket();
    else {
      enterInbox();
      if (selected) setSelected(null);
    }
  }, [inboxMode, selected, setSelected, enterInbox, recallOpenTicket]);
  // This view is hidden, not unmounted, when another view opens. Leaving counts as
  // navigating, so a followed mention is not still highlighted on return.
  useEffect(() => {
    if (hidden) clearMention();
  }, [hidden, clearMention]);
  const { openTickets } = usePreferences();
  const [narrowDetail, setNarrowDetail] = useState(false);
  const [overviewPanes, setOverviewPanes] = useState<
    Record<string, PlanOverviewPane>
  >({});
  const listRef = useRef<HTMLElement>(null);
  const workspaceRef = useRef<HTMLDivElement>(null);
  const planMainRef = useRef<HTMLDivElement>(null);
  const { width: planLayoutWidth, connect: connectPlanLayout } =
    useContainerWidth<HTMLDivElement>();
  const planDetailsId = useId();
  const planDetailsToggleRef = useRef<HTMLButtonElement>(null);
  const connectPlanDetails = useCallback((column: HTMLElement | null) => {
    if (!column) return;
    return () => {
      if (column.contains(document.activeElement)) {
        planDetailsToggleRef.current?.focus({ preventScroll: true });
      }
    };
  }, []);
  // The content panel’s width, not the window’s: collapsing the sidebar gives it back.
  const narrow = useNarrowPane(workspaceRef, STACK_MIN_WIDTH);
  const roomForThree = !useNarrowPane(workspaceRef, BESIDE_THREE_MIN_WIDTH);
  // Overview and Flow are scoped to one visit. List and Board use the layout
  // the Plan was given, else the shared preference.
  const planScope = workspace.trash ? "" : workspace.navigation.plan;
  const reportPlanActivity = usePlanLastLook(
    hidden || inboxMode ? "" : planScope,
  );
  const { planView, setPlanView, overviewScroll } = workspace;
  useEffect(() => {
    if (!workspace.navigation.plan) return;
    // A new Plan opens with its title in view, not where the last one scrolled.
    for (
      let node: HTMLElement | null = listRef.current;
      node && !node.classList.contains("ticket-workspace");
      node = node.parentElement
    )
      node.scrollTop = 0;
    const overview = listRef.current?.querySelector(".plan-overview-scroll");
    if (overview) overview.scrollTop = overviewScroll();
  }, [workspace.navigation, overviewScroll]);
  // A scope's list comes back to where it was left, once its rows are shown.
  const { loading, settleScroll, boardScroll, rememberScroll } = workspace;
  const boardLoading =
    workspace.layout === "board" &&
    !inboxMode &&
    workspace.board.columns.some((column) => column.loading);
  const savedBoardLimits = boardScroll()?.limits;
  const boardUnavailableKey =
    workspace.layout === "board" && !inboxMode
      ? workspace.board.columns
          .filter((column) =>
            isBoardColumnUnavailable(
              column,
              savedBoardLimits?.[column.id ?? column.status],
            ),
          )
          .map((column) => column.id ?? column.status)
          .join(",")
      : "";
  const planState = usePlanView(planScope);
  const scopedPlan = workspace.plans.find((item) => item.id === planScope);
  const filtersMenu = useFiltersMenu();
  const dependenciesOpen =
    planView === "dependencies" && scopedPlan && !inboxMode;
  const overviewPlan =
    planView === "overview" && !inboxMode ? scopedPlan : undefined;
  // Overview and Flow take the list pane's place whatever layout List remembers.
  const ticketLayout =
    overviewPlan || dependenciesOpen ? "list" : workspace.layout;
  const board = ticketLayout === "board" && !inboxMode;
  const overviewView = overviewPlan ? planState.view : null;
  const overviewWork = useMemo(
    () => (overviewView ? projectOverviewWork(overviewView) : null),
    [overviewView],
  );
  // The Overview comes back scrolled where it was left, once its content is in.
  const overviewId = overviewPlan?.id;
  const overviewLoaded = overviewWork !== null;
  const restoredOverview = useRef<string | null>(null);
  useLayoutEffect(() => {
    if (hidden || !overviewId) {
      restoredOverview.current = null;
      return;
    }
    if (!overviewLoaded || restoredOverview.current === overviewId) return;
    restoredOverview.current = overviewId;
    const scroll = listRef.current?.querySelector(".plan-overview-scroll");
    if (scroll) scroll.scrollTop = overviewScroll();
  }, [hidden, overviewId, overviewLoaded, overviewScroll]);
  const overviewOrder = useMemo(
    () =>
      overviewWork
        ? Object.values(overviewWork.sections)
            .flat()
            .map(({ ticket }) => ticket.reference)
        : [],
    [overviewWork],
  );
  const overviewIndex = selected ? overviewOrder.indexOf(selected) : -1;
  const overviewPosition =
    overviewIndex < 0
      ? null
      : { index: overviewIndex + 1, total: overviewOrder.length };
  const openAdjacent = (direction: 1 | -1) => {
    if (!overviewPlan) return workspace.openAdjacent(direction);
    if (overviewIndex < 0) return;
    const target = overviewOrder[overviewIndex + direction];
    if (target) setSelected(target);
  };
  const setPlanMode = (mode: PlanMode) => {
    if (mode === "overview" || mode === "dependencies") {
      setPlanView(mode);
      setNarrowDetail(!narrow && selected !== null);
    } else {
      // The Plan keeps its own choice; the preference is the default for Plans
      // not yet chosen for, and survives a restart.
      workspace.setPlanLayout(mode);
      setPlanView("tickets");
      setNarrowDetail(!narrow && selected !== null);
      if (!setPreference("ticketLayout", mode))
        workspace.setError(
          "Could not remember ticket layout. Check local storage and try again.",
        );
    }
  };
  const listSplit = useDefaultLayout({
    // Versioned: layouts saved by earlier builds (468px list) must not override
    // the 360px default.
    id: "ticketd.workspace.v3",
  });
  const boardSplit = useDefaultLayout({ id: "ticketd.workspace.board.v1" });
  const inboxSplit = useDefaultLayout({ id: "ticketd.workspace.inbox.v1" });
  const planSplit = useDefaultLayout({ id: "ticketd.workspace.plan.v1" });
  const flowSplit = useDefaultLayout({ id: "ticketd.workspace.flow.v1" });
  const splitMode = inboxMode
    ? "inbox"
    : dependenciesOpen
      ? "flow"
      : scopedPlan && ticketLayout === "list"
        ? "plan"
        : ticketLayout;
  const groupRef = useGroupRef();
  const listPanelRef = usePanelRef();
  const detailPanelRef = usePanelRef();
  const activeSplit = useRef<keyof typeof LIST_WIDTH | "flow">(splitMode);
  const splitLayouts = useRef<{
    list: Layout | undefined;
    plan: Layout | undefined;
    flow: Layout | undefined;
    inbox: Layout | undefined;
    board: Layout;
  }>({
    list: listSplit.defaultLayout,
    plan: planSplit.defaultLayout,
    flow: flowSplit.defaultLayout,
    inbox: inboxSplit.defaultLayout,
    board: boardSplit.defaultLayout ?? BOARD_SPLIT,
  });
  const focusPane = useRef<
    "detail" | "chat" | { reference: string | null } | null
  >(null);
  // A ticket opened from the Chat open beside the Inbox: the Chat takes the
  // list's place and the ticket the detail pane. `before` is the selection
  // to give back when it closes.
  const [besideChat, setBesideChat] = useState<{
    before: string | null;
  } | null>(null);
  const besideBefore = useRef<string | null>(null);
  const chatOpen = inboxMode && Boolean(triage?.chatId);
  if (besideChat && !chatOpen) setBesideChat(null);
  const chatBeside = besideChat !== null && selected !== null;
  // The Flow is not a list: a ticket beside it has nothing to step through.
  const listless =
    chatBeside || (Boolean(dependenciesOpen) && selected !== null);
  // Where the ticket replaces its origin, the way back names it: the Chat it
  // sits beside, or the Flow.
  const backTo =
    triage?.selection?.kind === "chat" && chatBeside
      ? triage.selection.chat.title
      : dependenciesOpen && selected !== null
        ? "Flow"
        : undefined;
  const closeBeside = () => {
    if (!besideChat) return;
    setBesideChat(null);
    setSelected(besideChat.before);
    focusPane.current = "chat";
    onCloseInboxBeside?.();
  };
  // Keep Inbox Chat's beside-ticket in step with Back and Forward history.
  const previousInboxBeside = useRef<string | null | undefined>(
    inboxBesideRecord,
  );
  const hadInboxChat = useRef(chatOpen);
  useEffect(() => {
    const previousRecord = previousInboxBeside.current;
    previousInboxBeside.current = inboxBesideRecord;
    const wasChatOpen = hadInboxChat.current;
    hadInboxChat.current = chatOpen;
    if (inboxBesideRecord === undefined) return;
    if (inboxBesideRecord === null) {
      if (previousRecord && besideChat) {
        setBesideChat(null);
        setSelected(besideChat.before);
        focusPane.current = "chat";
      }
      return;
    }
    if (chatOpen && (!inboxBesideChat || triage?.chatId === inboxBesideChat)) {
      if (!besideChat)
        setBesideChat({ before: besideBefore.current ?? selected });
      if (selected !== inboxBesideRecord) {
        setSelected(inboxBesideRecord);
        focusPane.current = "detail";
      }
      return;
    }
    if (triage?.selection || wasChatOpen) onCloseInboxBeside?.();
  }, [
    inboxBesideRecord,
    inboxBesideChat,
    chatOpen,
    triage?.chatId,
    triage?.selection,
    besideChat,
    selected,
    setSelected,
    onCloseInboxBeside,
  ]);
  const boardScrollLeft = useRef<number | null>(null);
  const overviewTrigger = useRef<{
    reference: string;
    element: HTMLElement;
  } | null>(null);
  useLayoutEffect(() => {
    if (focusPane.current === "detail")
      document.getElementById("detail-heading")?.focus();
    if (focusPane.current === "chat")
      workspaceRef.current
        ?.querySelector<HTMLElement>("[data-inbox-chat] #chat-heading")
        ?.focus();
    if (
      focusPane.current &&
      focusPane.current !== "detail" &&
      focusPane.current !== "chat"
    ) {
      const { reference } = focusPane.current;
      const board =
        listRef.current?.querySelector<HTMLElement>(".ticket-board");
      if (board && boardScrollLeft.current !== null)
        board.scrollLeft = boardScrollLeft.current;
      // Closing clears selection before this effect runs. Keep the ticket being
      // viewed at return time, including navigation within details, independently.
      if (dependenciesOpen) {
        // The Flow keeps its own selection: focus goes back to that card.
        workspaceRef.current
          ?.querySelector<HTMLElement>('.plan-map-card[aria-pressed="true"]')
          ?.focus({ preventScroll: true });
      } else if (overviewPlan) {
        const row = reference
          ? listRef.current?.querySelector<HTMLElement>(
              `[data-overview-reference="${reference}"]`,
            )
          : null;
        const trigger = overviewTrigger.current;
        const opener =
          trigger?.reference === reference &&
          listRef.current?.contains(trigger.element)
            ? trigger.element
            : null;
        const target = [row, opener].find(
          (element) =>
            element &&
            !element.closest('[hidden], [inert], [aria-hidden="true"]'),
        );
        (target ?? listRef.current?.querySelector("h1"))?.focus();
      } else {
        const target = reference
          ? listRef.current?.querySelector<HTMLElement>(
              board
                ? `[data-board-reference="${reference}"]`
                : `[data-ticket-reference="${reference}"]`,
            )
          : null;
        (target ?? document.getElementById("tickets-heading"))?.focus({
          preventScroll: true,
        });
      }
    }
    focusPane.current = null;
  });
  useLayoutEffect(() => {
    if (fullWidthRequest)
      workspaceRef.current
        ?.querySelector<HTMLElement>("#detail-heading")
        ?.focus({ preventScroll: true });
  }, [fullWidthRequest]);
  // On the board an open card is a peek over its right side; the columns keep
  // their width (S5). Narrow windows stack as before; Expand takes the page.
  // The panes' motion (use-pane-motion): the layout changes at once and a pane
  // that has just left stays on screen for one exit. On the board the document
  // keeps its peek while it fades out after Escape.
  const mode: PaneMode = !displayedSelection
    ? "closed"
    : expanded
      ? "expanded"
      : "split";
  // Open beside (a ticket chip's menu): a second ticket opens in a new pane to
  // the right of the one being read, which stays where it is. Where the window
  // fits only two tickets the list steps aside. Back, Close and the pane's own
  // return close it.
  const [besideTicket, setBesideTicket] = useState<string | null>(null);
  if (besideTicket !== null && (!selected || besideTicket === selected))
    setBesideTicket(null);
  const canOpenBeside =
    (mode === "split" || mode === "expanded") &&
    !narrow &&
    !inboxMode &&
    !hidden &&
    !chatBeside;
  const besideOpen =
    besideTicket !== null &&
    besideTicket !== selected &&
    canOpenBeside &&
    !!selected;
  useBackLayer(besideOpen, () => setBesideTicket(null));
  const besideLayout = besideOpen
    ? expanded || board || !roomForThree
      ? "two"
      : "three"
    : null;
  const besidePosition =
    workspace.layout === "board" || overviewPlan
      ? null
      : workspace.positionFor(besideTicket);
  const besideOutsideResults =
    besideOpen &&
    !besidePosition &&
    !overviewPlan &&
    !(workspace.layout === "board"
      ? workspace.board.columns.some((column) => column.loading)
      : workspace.loading) &&
    !workspace.queryError &&
    !(
      workspace.layout === "board"
        ? workspace.board.columns.flatMap((column) => column.tickets)
        : workspace.tickets
    ).some((ticket) => ticket.reference === besideTicket);
  // Apply each split mode's width when entering split mode or changing modes
  // while split. Use useEffect so panel constraints (e.g. removing list's
  // 480px cap for Flow) are already registered with the panel group.
  const wasSplit = useRef(false);
  useEffect(() => {
    const active =
      mode === "split" && !narrow && !board && !chatBeside && !besideOpen;
    if (!active) {
      activeSplit.current = splitMode;
      wasSplit.current = false;
      return;
    }
    if (wasSplit.current && activeSplit.current === splitMode) return;
    activeSplit.current = splitMode;
    wasSplit.current = true;
    const layout = splitLayouts.current[splitMode];
    let cancel = () => {};
    const apply = () => {
      cancel();
      if (layout) cancel = setLayoutWhenReady(groupRef, layout);
      else if (splitMode === "flow") detailPanelRef.current?.resize(520);
      else listPanelRef.current?.resize(LIST_WIDTH[splitMode]);
    };
    apply();
    if (splitMode !== "flow") return () => cancel();
    // Removing #list's 480px maxSize re-registers the panel in Group on the
    // following render; re-apply once that commit has updated constraints.
    const frame = window.requestAnimationFrame(apply);
    return () => {
      window.cancelAnimationFrame(frame);
      cancel();
    };
  }, [
    mode,
    narrow,
    board,
    chatBeside,
    besideOpen,
    splitMode,
    groupRef,
    listPanelRef,
    detailPanelRef,
  ]);
  // Opening a third pane: the list keeps its width and the two tickets share
  // the rest, so the ticket being read stays on the left of the new one.
  useEffect(() => {
    if (besideLayout !== "three") return;
    const width = workspaceRef.current?.clientWidth ?? 0;
    if (width <= 0) return;
    const list = Math.min(
      LIST_WIDTH[splitMode as keyof typeof LIST_WIDTH] ?? 360,
      480,
    );
    const each = ((width - list) / 2 / width) * 100;
    // The beside pane registers a frame after it mounts.
    return setLayoutWhenReady(groupRef, {
      list: (list / width) * 100,
      detail: each,
      beside: each,
    });
  }, [besideLayout, splitMode, groupRef]);
  const { arrival, leaving } = usePaneMotion(mode);
  const detailLeaving = leaving?.pane === "detail";
  const peek =
    board &&
    !narrow &&
    !expanded &&
    !besideOpen &&
    (selected !== null || (detailLeaving && leaving.from === "split"));
  // A pane that stays for its exit is out of the panel library's layout, so it
  // is placed over the others at the width it had. That width is the one it had
  // beside the other pane: by the time this commit's effects run the layout has
  // already changed, and the panel library reports the whole group.
  const paneWidths = usePaneWidths(workspaceRef, mode);
  useLayoutEffect(() => {
    if (!leaving || leaving.from !== "split" || narrow || board) return;
    const width = paneWidths.current[leaving.pane];
    if (width === null) return;
    const host = workspaceRef.current;
    host?.style.setProperty("--pane-leaving-width", `${width}px`);
    return () => void host?.style.removeProperty("--pane-leaving-width");
  }, [leaving, narrow, board, paneWidths]);
  // The document owns J/K and Escape unless editing or an overlay owns them.
  useEffect(() => {
    if (!selected || hidden) return;
    const onKey = (event: KeyboardEvent) => {
      const target = event.target;
      const inDetail =
        target instanceof HTMLElement && Boolean(target.closest("#detail"));
      const inBeside =
        target instanceof HTMLElement && Boolean(target.closest("#beside"));
      const escapeAnywhere =
        event.key === "Escape" &&
        (listless || expanded || peek || besideOpen) &&
        target instanceof HTMLElement &&
        (target === document.body ||
          Boolean(workspaceRef.current?.contains(target)));
      if (
        !["Escape", "j", "k"].includes(event.key) ||
        // A ticket beside a Chat or the Flow has no list to walk.
        (listless && event.key !== "Escape") ||
        event.defaultPrevented ||
        event.metaKey ||
        event.ctrlKey ||
        event.altKey ||
        event.isComposing ||
        // A held J or K swaps on every repeat, as it does from the list (the
        // input guard makes each one instant). A held Escape closes once.
        (event.repeat && event.key === "Escape") ||
        !(target instanceof HTMLElement) ||
        (!inDetail &&
          !(event.key === "Escape" && (inBeside || escapeAnywhere))) ||
        target.isContentEditable ||
        target.closest(
          'input, textarea, select, [role=combobox], [role=menu]:not([data-state="closed"], [data-state="closed"] *), [role=dialog]:not([data-state="closed"], [data-state="closed"] *), [role=alertdialog]:not([data-state="closed"], [data-state="closed"] *), [data-slot=popover-content]:not([data-state="closed"], [data-state="closed"] *)',
        ) ||
        (event.key === "Escape" &&
          Boolean(
            workspaceRef.current?.querySelector(
              ".detail-content:not([hidden], [data-leaving]) .ticket-editor[data-ticket-editing-body]",
            ),
          ) &&
          !document.querySelector(
            '[role=dialog]:not([data-state="closed"], [data-state="closed"] *), [role=alertdialog]:not([data-state="closed"], [data-state="closed"] *), [role=menu]:not([data-state="closed"], [data-state="closed"] *), [role=listbox]:not([data-state="closed"], [data-state="closed"] *), [data-slot=popover-content]:not([data-state="closed"], [data-state="closed"] *)',
          ))
      )
        return;
      event.preventDefault();
      if (event.key === "Escape" && besideOpen) setBesideTicket(null);
      else if (event.key === "Escape" && chatBeside) closeBeside();
      else if (event.key === "Escape") {
        focusPane.current = { reference: selected };
        setSelected(null);
      } else openAdjacent(event.key === "j" ? 1 : -1);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });
  const [previousNarrow, setPreviousNarrow] = useState(narrow);
  if (previousNarrow !== narrow) {
    setPreviousNarrow(narrow);
    if (narrow && selected) setNarrowDetail(true);
  }
  const [previousSelection, setPreviousSelection] =
    useState(displayedSelection);
  const selectionChanged = previousSelection !== displayedSelection;
  if (selectionChanged) {
    setPreviousSelection(displayedSelection);
    setNarrowDetail(displayedSelection !== null);
  }
  // Expansion belongs to the parent workspace. Reset it after the view commits.
  useLayoutEffect(() => {
    if (!displayedSelection && expanded) setExpanded(false);
  }, [displayedSelection, expanded, setExpanded]);
  // Choosing a sidebar scope while a ticket is open shows that scope's list, even
  // where the panes are stacked and the ticket would otherwise keep the screen.
  const [previousNavigation, setPreviousNavigation] = useState(
    workspace.navigation,
  );
  if (previousNavigation !== workspace.navigation) {
    setPreviousNavigation(workspace.navigation);
    // A scope that brought back its open ticket shows it.
    if (!selectionChanged) setNarrowDetail(false);
  }
  // A Chat link can reopen the already-selected ticket. Handle the request
  // independently of selection so the first visible frame is full width.
  const [seenFullWidthRequest, setSeenFullWidthRequest] =
    useState(fullWidthRequest);
  if (seenFullWidthRequest !== fullWidthRequest) {
    setSeenFullWidthRequest(fullWidthRequest);
    if (planView === "dependencies") setPlanView("overview");
    setNarrowDetail(true);
    setExpanded(true);
  }
  // With a ticket open beside the list, the Plan's header is that pane's first
  // row, level with the ticket's header. In a narrow window a stacked ticket
  // replaces the Plan and wears its own way back, so the Plan header steps
  // aside instead of stacking above it.
  const besideList = mode === "split" && !narrow && !board;
  const narrowTicket = Boolean(displayedSelection) && narrow && narrowDetail;
  const ticketPaneVisible =
    !hidden &&
    !inboxMode &&
    !overviewPlan &&
    !dependenciesOpen &&
    !expanded &&
    !narrowTicket;
  useLayoutEffect(() => {
    if (hidden) return;
    const rows =
      ticketPaneVisible && workspace.layout === "list"
        ? listRef.current?.querySelector<HTMLElement>(".ticket-scroll")
        : null;
    const content = rows?.querySelector<HTMLElement>(".ticket-rows");
    let clampedTop: number | null = null;
    let shortened = false;
    const restore = () =>
      settleScroll(
        loading || boardLoading,
        rows
          ? (top, resultShortened) => {
              shortened = resultShortened;
              rows.scrollTop = top;
              markProgrammaticScroll(rows);
              clampedTop =
                content && Math.abs(rows.scrollTop - top) > 1 ? top : null;
              return clampedTop === null;
            }
          : undefined,
      );
    const top = restore();
    if (!ticketPaneVisible) return;
    if (rows && top === null) {
      const rowCount = content?.childElementCount;
      let contentHeight = content?.offsetHeight ?? 0;
      let viewportHeight = rows.clientHeight;
      markProgrammaticScroll(rows);
      const stopRestoring = () => {
        rememberScroll(rows.scrollTop, true);
        cleanup();
      };
      const savedTop = clampedTop;
      let observer =
        content && savedTop !== null && typeof ResizeObserver !== "undefined"
          ? new ResizeObserver(() => {
              if (!observer) return;
              const nextContentHeight = content.offsetHeight;
              const nextViewportHeight = rows.clientHeight;
              const grew = nextContentHeight > contentHeight;
              const viewportChanged = nextViewportHeight !== viewportHeight;
              contentHeight = nextContentHeight;
              viewportHeight = nextViewportHeight;
              const resizeAloneReachedOffset =
                shortened &&
                viewportChanged &&
                !grew &&
                rows.scrollHeight - nextViewportHeight >= savedTop - 1;
              // A short result keeps its clamped place on a viewport-only resize.
              if (
                content.childElementCount !== rowCount ||
                resizeAloneReachedOffset
              )
                stopRestoring();
              else if (grew && restore() !== null) cleanup();
            })
          : null;
      // Ticket rows also use Space and the arrows for selection and focus.
      const unwatch = watchManualScroll([rows], stopRestoring, {
        scrollKeys: ["PageUp", "PageDown"],
      });
      function cleanup() {
        unwatch();
        observer?.disconnect();
        observer = null;
      }
      if (content && observer) {
        // List padding can finish layout after the rows reach their full height.
        observer.observe(content, { box: "border-box" });
        observer.observe(rows);
      }
      return cleanup;
    }
    if (top === null) return;
    const boardEl =
      listRef.current?.querySelector<HTMLElement>(".ticket-board");
    const across = boardScroll();
    const unavailable = boardUnavailableKey
      ? new Set(boardUnavailableKey.split(","))
      : undefined;
    if (boardEl && across) {
      applyBoardScroll(boardEl, across, unavailable);
      markProgrammaticScroll(boardEl);
      for (const body of boardEl.querySelectorAll<HTMLElement>(
        ".board-column-body",
      ))
        markProgrammaticScroll(body);
    }
  }, [
    hidden,
    ticketPaneVisible,
    workspace.layout,
    loading,
    boardLoading,
    boardUnavailableKey,
    settleScroll,
    boardScroll,
    rememberScroll,
    workspace.navigation,
  ]);
  const planHeaderState = usePlanHeaderState(scopedPlan?.id);
  const planMainObjectActive = Boolean(
    !hidden && scopedPlan && !inboxMode && !selected && !besideList,
  );
  const mainTabs = useMainObjectTabs();
  const sharedPanel = useMainObjectPanelState(mainTabs);
  const planTabStore = useMemo(
    () =>
      scopedPlan
        ? mainTabs.registry.forOwner({ kind: "plan", id: scopedPlan.id })
        : null,
    [mainTabs.registry, scopedPlan],
  );
  const planPanelWidth = clampTabsPanelWidth(
    sharedPanel.width,
    planLayoutWidth,
  );
  const planTabsLayout = useRecordTabsLayout({
    store: planMainObjectActive ? planTabStore : null,
    open: planMainObjectActive && sharedPanel.open,
    canvasWidth: planLayoutWidth,
    panelWidth: planPanelWidth,
    mainRef: planMainRef,
    setPanelOpen: mainTabs.registry.setPanelOpen,
    preserveOpenerOnReopen: true,
  });
  const planTabsPanelOpen = planTabsLayout.open;
  const planTabsExpanded = planTabsLayout.expanded;
  const planOwnerKey = scopedPlan ? mainObjectKey("plan", scopedPlan.id) : null;
  const {
    detailsDocked: planDetailsDocked,
    detailsOpen: planDetailsOpen,
    toggleDetails: togglePlanDetails,
    closeDetails: closePlanDetails,
  } = useMainObjectDetailsState({
    canvasWidth: planLayoutWidth,
    tabsPanelOpen: planTabsPanelOpen,
    panelWidth: planPanelWidth,
    // Design v4: the Plan boards show Details open, once the width is known.
    defaultOpen: planLayoutWidth > 0,
    enabled: planMainObjectActive,
    ownerKey: planOwnerKey,
    // A Plan's page reads well beside its Details down to the tabs' main width.
    minWidth: MIN_MAIN_WIDTH + DETAILS_COLUMN_WIDTH,
  });
  // A Plan's discussion stands where Details does, on the same room's terms.
  const [planSideHost, setPlanSideHost] = useState<HTMLDivElement | null>(null);
  const [closePlanDiscussion, setClosePlanDiscussion] = useState<
    (() => void) | null
  >(null);
  const claimPlanSide = useCallback((close: () => void) => {
    setClosePlanDiscussion(() => close);
    return () => setClosePlanDiscussion(null);
  }, []);
  const planSide = useMemo(
    () => ({
      host: planDetailsDocked || narrow ? null : planSideHost,
      claim: claimPlanSide,
    }),
    [planDetailsDocked, narrow, planSideHost, claimPlanSide],
  );
  const outerPlanNavigation = useContext(PlanNavigation);
  const outerTicketNavigation = useContext(TicketNavigation);
  const planRecordTabsEnabled = Boolean(
    planMainObjectActive &&
    planTabStore &&
    mainTabs.extensions.stageRenderers?.record,
  );
  const openTicketFromPlan = useCallback(
    (reference: string, options?: RecordClickOptions) => {
      if (planRecordTabsEnabled && planTabStore) {
        if (options?.promote) {
          if (mainTabs.extensions.recordContext) {
            mainTabs.extensions.recordContext.onPromoteRecord({
              recordKind: "ticket",
              reference,
              ...(options.title && { title: options.title }),
            });
          } else {
            setSelected(reference);
            setNarrowDetail(true);
            if (narrow) focusPane.current = "detail";
          }
          return;
        }
        planTabStore.open(
          {
            kind: "record",
            recordKind: "ticket",
            id: reference,
            reference,
            title: options?.title ?? reference,
          },
          options?.keep ? { keep: true } : undefined,
        );
        return;
      }
      setSelected(reference);
      setNarrowDetail(true);
      if (narrow) focusPane.current = "detail";
    },
    [
      planRecordTabsEnabled,
      planTabStore,
      mainTabs.extensions.recordContext,
      setSelected,
      narrow,
    ],
  );
  const openPlanFromPlan = useCallback(
    (planId: string, options?: RecordClickOptions) => {
      const planTitle =
        options?.title ??
        workspace.plans.find((item) => item.id === planId)?.name ??
        "Plan";
      if (planRecordTabsEnabled && planTabStore) {
        if (options?.promote) {
          if (mainTabs.extensions.recordContext) {
            mainTabs.extensions.recordContext.onPromoteRecord({
              recordKind: "plan",
              id: planId,
              title: planTitle,
            });
          } else {
            outerPlanNavigation?.(planId, options);
          }
          return;
        }
        planTabStore.open(
          {
            kind: "record",
            recordKind: "plan",
            id: planId,
            title: planTitle,
          },
          options?.keep ? { keep: true } : undefined,
        );
        return;
      }
      outerPlanNavigation?.(planId, options);
    },
    [
      planRecordTabsEnabled,
      planTabStore,
      mainTabs.extensions.recordContext,
      outerPlanNavigation,
      workspace.plans,
    ],
  );
  const rememberOverviewPane = useSteady((next: PlanOverviewPane) => {
    if (!overviewId) return;
    setOverviewPanes((previous) =>
      previous[overviewId] === next
        ? previous
        : { ...previous, [overviewId]: next },
    );
  });
  const rememberOverviewScroll = useSteady(workspace.rememberOverview);
  const openOverviewTicket = useSteady(
    (
      reference: string,
      trigger?: HTMLElement,
      options?: RecordClickOptions,
    ) => {
      overviewTrigger.current = trigger
        ? { reference, element: trigger }
        : null;
      openTicketFromPlan(reference, options);
    },
  );
  useBackLayer(
    planMainObjectActive &&
      (planTabsExpanded || (planDetailsOpen && planDetailsDocked)),
    () => {
      if (planTabsExpanded) planTabsLayout.restore();
      else closePlanDetails();
    },
  );
  const openPlanAttachmentInTabs = useCallback<MainObjectAttachmentOpener>(
    (attachment, options) => {
      if (!planTabStore) return;
      planTabStore.open(
        {
          kind: "attachment",
          title: attachment.display_name || attachment.original_filename,
          target: { id: attachment.id, initial: attachment },
        },
        options,
      );
    },
    [planTabStore],
  );
  const openPlanAttachmentUriInTabs = useCallback(
    (uri: string, label: string | undefined) => {
      if (!planTabStore) return;
      const fallback = uri.split("/").filter(Boolean).pop() ?? "File";
      planTabStore.open({
        kind: "attachment",
        title: label?.trim() || fallback,
        target: { uri },
      });
    },
    [planTabStore],
  );
  const openPlanBrowserUrlInTabs = useCallback(
    (url: string) => {
      if (!planTabStore) return;
      openBrowserTab(planTabStore, url);
    },
    [planTabStore],
  );
  const openPlanDocumentInTabs = useCallback<MainObjectDocumentOpener>(
    (documentId, options) => {
      if (!planTabStore) return;
      const knownHeading = planState.view?.documents.find(
        (doc) => doc.id === documentId,
      )?.heading;
      openDocumentInMainObjectTab(planTabStore, documentId, {
        title: options?.title?.trim() || knownHeading || "Document",
        keep: options?.keep,
      });
    },
    [planTabStore, planState.view?.documents],
  );
  const activePlanDocumentId = useActiveTabDocumentId(
    planTabStore,
    planTabsPanelOpen,
  );
  const planTabSnapshot = useSyncExternalStore(
    planTabStore ? planTabStore.subscribe : NOOP_SUBSCRIBE,
    planTabStore ? planTabStore.snapshot : NULL_TAB_SNAPSHOT,
  );
  const activePlanTicketRef = useMemo(() => {
    if (!planTabsPanelOpen || !planTabSnapshot) return null;
    const activeKey = planTabSnapshot.active ?? planTabSnapshot.open[0]?.key;
    const activeTab = planTabSnapshot.open.find((tab) => tab.key === activeKey);
    return activeTab?.kind === "record" && activeTab.recordKind === "ticket"
      ? (activeTab.reference ?? activeTab.id)
      : null;
  }, [planTabSnapshot, planTabsPanelOpen]);
  const flowTicketTabOwner = useRef<typeof planTabStore>(null);
  useLayoutEffect(() => {
    const previousOwner = flowTicketTabOwner.current;
    flowTicketTabOwner.current =
      dependenciesOpen && activePlanTicketRef ? planTabStore : null;
    // An owned tab closes through the tab store, outside the detail pane's return path.
    if (
      planMainObjectActive &&
      dependenciesOpen &&
      previousOwner === planTabStore &&
      previousOwner &&
      planTabSnapshot?.open.length === 0 &&
      document.activeElement === document.body
    ) {
      workspaceRef.current
        ?.querySelector<HTMLElement>('.plan-map-card[aria-pressed="true"]')
        ?.focus({ preventScroll: true });
    }
  }, [
    activePlanTicketRef,
    dependenciesOpen,
    planMainObjectActive,
    planTabSnapshot,
    planTabStore,
  ]);
  const planTabsRunningTerminal = Boolean(
    scopedPlan &&
    mainTabs.extensions.hasRunningTerminal?.({
      kind: "plan",
      id: scopedPlan.id,
    }),
  );
  const planHeader = scopedPlan && !inboxMode && (
    <PlanHeader
      key={scopedPlan.id}
      edit={planHeaderState}
      plan={scopedPlan}
      plans={workspace.plans}
      state={planState}
      mode={
        overviewPlan
          ? "overview"
          : dependenciesOpen
            ? "dependencies"
            : workspace.layout
      }
      onModeChange={setPlanMode}
      onShowTicketView={() => setPlanView("tickets")}
      compact={besideList}
      narrow={narrow}
      controls={
        <PlanListControls
          workspace={workspace}
          filtersMenu={filtersMenu}
          onOpen={openTicketFromPlan}
        />
      }
      {...(planMainObjectActive &&
        wayBack && {
          backTo: wayBack.name,
          onBack: wayBack.back,
        })}
      {...(planMainObjectActive && {
        detailsOpen: planDetailsOpen && !closePlanDiscussion,
        detailsDocked: planDetailsDocked,
        detailsId: planDetailsId,
        detailsToggleRef: planDetailsToggleRef,
        onToggleDetails: () => {
          if (!closePlanDiscussion) return togglePlanDetails();
          closePlanDiscussion();
          if (!planDetailsOpen) togglePlanDetails();
        },
        tabsOpen: planTabsPanelOpen,
        tabsRunningTerminal: planTabsRunningTerminal,
        onToggleTabs: planTabsLayout.togglePanel,
      })}
    />
  );
  // The Chat open beside the Inbox, where it is shown: in the detail pane, or in
  // the list's place while a ticket from its chips is beside it.
  const inboxChat =
    inboxMode && triage?.chatId ? (
      <TicketNavigation.Provider
        value={(reference) => {
          besideBefore.current = besideChat ? besideChat.before : selected;
          setBesideChat((open) => open ?? { before: selected });
          workspace.open(reference);
          focusPane.current = "detail";
        }}
      >
        <BesideTicket.Provider value={chatBeside ? selected : null}>
          <div className="inbox-chat-detail" data-inbox-chat>
            <Suspense fallback={null}>
              <ChatDetail
                key={triage.chatId}
                id={triage.chatId}
                visible={!hidden}
                expanded={expanded}
                single={narrow || expanded}
                returnLabel="Inbox"
                onExpand={() => setExpanded(true)}
                onReturn={() => {
                  // Expanded returns beside the Inbox; a narrow window returns to the list.
                  if (expanded) setExpanded(false);
                  else triage.choose(null);
                }}
                onClose={() => triage.choose(null)}
                // Read once, on mount: a Chat moved beside a ticket keeps focus on it.
                focusRequest={!chatBeside}
                onRequestsAnswered={() =>
                  workspaceRef.current
                    ?.querySelector<HTMLElement>(
                      '.inbox-entry[aria-current="true"] .inbox-ticket',
                    )
                    ?.focus({ preventScroll: true })
                }
              />
            </Suspense>
          </div>
        </BesideTicket.Provider>
      </TicketNavigation.Provider>
    ) : null;
  const detailBackTo = backTo ?? (expanded ? wayBack?.name : undefined);
  const detailPane = (
    <TicketDetailPane
      workspace={workspace}
      hidden={chatOpen && !chatBeside}
      beside={listless}
      {...(detailBackTo && { backTo: detailBackTo })}
      leaving={detailLeaving}
      peek={peek}
      {...(inboxMode && { context: "inbox" as const })}
      {...(overviewPlan && {
        overview: {
          position: overviewPosition,
          onAdjacent: openAdjacent,
          loaded: overviewWork !== null,
        },
      })}
      expanded={expanded}
      inboxTarget={inboxTarget}
      onExpand={() => {
        setExpanded(true);
        focusPane.current = "detail";
      }}
      onReturn={() => {
        // A ticket that replaced its Chat goes back to the Chat.
        if (chatBeside && !expanded) return closeBeside();
        // A ticket promoted from another main object goes back to it.
        if (expanded && wayBack) return wayBack.back();
        setExpanded(false);
        setNarrowDetail(false);
        focusPane.current = { reference: selected };
      }}
      onSelect={(value, mention) => {
        if (value === null && chatBeside) return closeBeside();
        if (value === null) focusPane.current = { reference: selected };
        if (value) workspace.open(value, mention);
        else setSelected(value, mention);
      }}
    />
  );

  const planWorkspaceContent = (
    <div
      ref={connectPlanLayout}
      className="main-object-workspace"
      data-tabs-expanded={planTabsExpanded ? "" : undefined}
      onFocusCapture={planTabsLayout.rememberFocus}
    >
      <div
        ref={planMainRef}
        className="main-object-main"
        inert={planTabsExpanded || undefined}
      >
        <TicketNavigation.Provider
          value={
            planRecordTabsEnabled ? openTicketFromPlan : outerTicketNavigation
          }
        >
          <PlanNavigation.Provider
            value={
              planRecordTabsEnabled ? openPlanFromPlan : outerPlanNavigation
            }
          >
            <MainObjectOpeners
              value={planMainObjectActive ? openPlanAttachmentInTabs : null}
              tabs={planMainObjectActive ? planTabStore : null}
              onOpenPanel={() => mainTabs.registry.setPanelOpen(true)}
            >
              <AttachmentOpenInPane.Provider
                value={
                  planMainObjectActive ? openPlanAttachmentUriInTabs : null
                }
              >
                {!besideList && !narrowTicket && planHeader && (
                  <div className="contents">{planHeader}</div>
                )}
                <ResizablePanelGroup
                  orientation="horizontal"
                  resizeTargetMinimumSize={{ fine: 8, coarse: 44 }}
                  // The split handle is hidden here; left enabled, the panel library still
                  // claims presses nearby, which stopped the sidebar's New menu from opening.
                  disabled={
                    narrow ||
                    expanded ||
                    !displayedSelection ||
                    peek ||
                    chatBeside ||
                    besideLayout === "two"
                  }
                  className={cn(
                    "ticket-workspace",
                    expanded && "expanded",
                    narrowDetail && "narrow-detail",
                    board && "board-layout",
                    !displayedSelection && "unselected",
                  )}
                  data-narrow={narrow || undefined}
                  data-chat-beside={chatBeside || undefined}
                  data-ticket-beside={besideLayout ?? undefined}
                  data-peek={peek || undefined}
                  data-pane-arrival={arrival ?? undefined}
                  data-pane-leaving={leaving?.pane}
                  groupRef={groupRef}
                  defaultLayout={
                    splitMode === "inbox"
                      ? inboxSplit.defaultLayout
                      : splitMode === "board"
                        ? (boardSplit.defaultLayout ?? BOARD_SPLIT)
                        : splitMode === "flow"
                          ? flowSplit.defaultLayout
                          : splitMode === "plan"
                            ? planSplit.defaultLayout
                            : listSplit.defaultLayout
                  }
                  onLayoutChanged={(layout, meta) => {
                    const current = activeSplit.current;
                    // Only real drag resizes persist a split width; full-width modes
                    // and mode transitions must not overwrite another mode's default.
                    if (meta.isUserInteraction && !besideOpen) {
                      splitLayouts.current[current] =
                        meta.requestedLayout ?? layout;
                      (current === "inbox"
                        ? inboxSplit
                        : current === "board"
                          ? boardSplit
                          : current === "flow"
                            ? flowSplit
                            : current === "plan"
                              ? planSplit
                              : listSplit
                      ).onLayoutChanged(layout, meta);
                    }
                  }}
                  hidden={hidden}
                >
                  <ResizablePanel
                    id="list"
                    panelRef={listPanelRef}
                    // A narrower window takes the room from the ticket, so the
                    // list keeps the width it was designed or dragged to.
                    groupResizeBehavior="preserve-pixel-size"
                    minSize={inboxMode ? 360 : 300}
                    maxSize={
                      !inboxMode &&
                      !board &&
                      !dependenciesOpen &&
                      selected &&
                      !narrow &&
                      !expanded
                        ? 480
                        : undefined
                    }
                    defaultSize={
                      splitMode === "flow" ? undefined : LIST_WIDTH[splitMode]
                    }
                  >
                    <div style={{ display: "contents" }}>
                      {inbox ??
                        (overviewPlan ? (
                          <PlanSideContext value={planSide}>
                            <PlanOverview
                              key={overviewPlan.id}
                              plan={overviewPlan}
                              plans={workspace.plans}
                              state={planState}
                              work={overviewWork}
                              projects={workspace.projects}
                              paneRef={listRef}
                              activityVisible={
                                !expanded && !(narrow && narrowDetail)
                              }
                              onActivitySeen={reportPlanActivity}
                              header={besideList ? planHeader : null}
                              initialPane={overviewPanes[overviewPlan.id]}
                              onPaneChange={rememberOverviewPane}
                              onScroll={rememberOverviewScroll}
                              selected={selected ?? activePlanTicketRef}
                              onOpen={openOverviewTicket}
                            />
                          </PlanSideContext>
                        ) : (
                          <>
                            {dependenciesOpen && (
                              <div
                                className="plan-flow-pane"
                                data-beside={besideList || undefined}
                              >
                                {besideList && planHeader}
                                <PlanFlow
                                  key={`flow:${scopedPlan.id}`}
                                  id={scopedPlan.id}
                                  active={!hidden}
                                  openTicket={selected ?? activePlanTicketRef}
                                  tickets={planState.view?.members}
                                  readPlace={workspace.flowPlace}
                                  onPlaceChange={workspace.rememberFlow}
                                  emptyPlan={
                                    planState.view && (
                                      <PlanEmptyState
                                        view={planState.view}
                                        onAdd={() => planState.setAdding(true)}
                                      />
                                    )
                                  }
                                  onOpen={(reference, options) => {
                                    if (planRecordTabsEnabled) {
                                      openTicketFromPlan(reference, options);
                                      return;
                                    }
                                    workspace.open(reference);
                                    setNarrowDetail(true);
                                    focusPane.current = "detail";
                                  }}
                                />
                              </div>
                            )}
                            <TicketListPane
                              // Kept mounted under the Flow: Board scroll and drafts survive it.
                              hidden={Boolean(dependenciesOpen)}
                              navigator={
                                activePlanTicketRef !== null &&
                                !planTabsExpanded
                              }
                              visible={
                                !hidden &&
                                !dependenciesOpen &&
                                !expanded &&
                                !narrowTicket
                              }
                              {...(coldStartSkeleton !== undefined && {
                                coldStartSkeleton,
                              })}
                              {...(holdColdSkeleton !== undefined && {
                                holdColdSkeleton,
                              })}
                              {...(onColdStartSkeletonDone && {
                                onColdStartSkeletonDone,
                              })}
                              workspace={workspace}
                              bulk={bulk}
                              listRef={listRef}
                              planState={planState}
                              projectNotice={projectNotice}
                              {...(scopedPlan && { filtersMenu })}
                              {...(planRecordTabsEnabled && {
                                selectedOverride: activePlanTicketRef,
                              })}
                              planHeader={
                                besideList && !dependenciesOpen
                                  ? planHeader
                                  : null
                              }
                              onCreate={onCreate}
                              onOpen={(reference, options) => {
                                if (planRecordTabsEnabled) {
                                  openTicketFromPlan(reference, options);
                                  return;
                                }
                                if (workspace.layout === "board")
                                  boardScrollLeft.current =
                                    listRef.current?.querySelector(
                                      ".ticket-board",
                                    )?.scrollLeft ?? 0;
                                setSelected(reference);
                                setNarrowDetail(true);
                                if (narrow || board)
                                  focusPane.current = "detail";
                                // The Open tickets preference: a ticket opened from the list may
                                // take the full width. Narrow windows already show it that way.
                                else if (!board && openTickets === "expanded") {
                                  setExpanded(true);
                                  focusPane.current = "detail";
                                }
                              }}
                            />
                          </>
                        ))}
                    </div>
                  </ResizablePanel>
                  <ResizableHandle
                    overlay
                    className="split-handle"
                    aria-label="Resize ticket list"
                  />
                  <ResizablePanel
                    id="detail"
                    panelRef={detailPanelRef}
                    minSize={besideOpen ? 440 : 520}
                    // The panel library makes its content box `overflow: auto` with an
                    // auto height, so a percentage-height child never gets a bound and the
                    // wheel scrolls nothing. Bound it here; `.detail-scroll` is the scroller.
                    style={DETAIL_PANEL_STYLE}
                  >
                    {/* In the Inbox the Chat stays in this one place whether or not a
                ticket is beside it (the list steps aside), so its scroll,
                sub-agent views and pending state never reset. Elsewhere the
                ticket is the panel's only child, which bounds its scroller. */}
                    {inboxMode ? (
                      <div
                        className="inbox-detail"
                        data-beside={
                          chatBeside
                            ? narrow || expanded
                              ? "stacked"
                              : "split"
                            : undefined
                        }
                      >
                        {inboxChat}
                        {detailPane}
                      </div>
                    ) : (
                      <OpenTicketBeside.Provider
                        value={
                          canOpenBeside && selected
                            ? (reference) =>
                                reference === selected
                                  ? undefined
                                  : setBesideTicket(reference)
                            : null
                        }
                      >
                        {detailPane}
                      </OpenTicketBeside.Provider>
                    )}
                  </ResizablePanel>
                  {besideOpen && besideTicket && (
                    <>
                      <ResizableHandle
                        overlay
                        aria-label="Resize opened ticket"
                      />
                      <ResizablePanel
                        id="beside"
                        minSize={440}
                        style={DETAIL_PANEL_STYLE}
                      >
                        <StatusLineRegion>
                          <LazyTicketDetails
                            key={besideTicket}
                            besidePane
                            selected={besideTicket}
                            mention={null}
                            expanded={false}
                            onExpand={() => {
                              // The ticket takes the whole detail, as Expand does.
                              const reference = besideTicket;
                              setBesideTicket(null);
                              workspace.open(reference);
                              setExpanded(true);
                              focusPane.current = "detail";
                            }}
                            onReturn={() => setBesideTicket(null)}
                            setSelected={(reference) =>
                              setBesideTicket(reference)
                            }
                            opened={[besideTicket]}
                            onMentionReady={() => {}}
                            onClearMention={() => {}}
                            projects={workspace.projects}
                            plans={workspace.plans}
                            position={besidePosition}
                            outsideResults={besideOutsideResults}
                            readReviewQueue={workspace.readReviewQueue}
                            returnLabel={workspace.scopeName}
                            backTo={selected ?? ""}
                          />
                        </StatusLineRegion>
                      </ResizablePanel>
                    </>
                  )}
                </ResizablePanelGroup>
              </AttachmentOpenInPane.Provider>
            </MainObjectOpeners>
          </PlanNavigation.Provider>
        </TicketNavigation.Provider>
        {planMainObjectActive &&
          scopedPlan &&
          planDetailsOpen &&
          planDetailsDocked && (
            <MainObjectDetailsPopover
              id={planDetailsId}
              open
              onClose={closePlanDetails}
              returnFocus={planDetailsToggleRef}
            >
              <PlanDetailsSidebar
                plan={scopedPlan}
                view={planState.view}
                failed={Boolean(planState.loadError)}
                showLatestUpdate={!overviewPlan}
                onNavigate={closePlanDetails}
                onOpenFile={openPlanAttachmentInTabs}
                onOpenTicket={openTicketFromPlan}
              />
            </MainObjectDetailsPopover>
          )}
      </div>
      {planMainObjectActive && (
        <div
          ref={setPlanSideHost}
          className="plan-discussion-column"
          inert={planTabsExpanded || undefined}
        />
      )}
      {planMainObjectActive &&
        scopedPlan &&
        planDetailsOpen &&
        !planDetailsDocked &&
        !closePlanDiscussion && (
          <aside
            ref={connectPlanDetails}
            id={planDetailsId}
            className="main-details-column"
            data-details-column=""
            inert={planTabsExpanded || undefined}
            aria-label="Plan details"
          >
            <div className="main-details-header">Details</div>
            <PlanDetailsSidebar
              plan={scopedPlan}
              view={planState.view}
              failed={Boolean(planState.loadError)}
              showLatestUpdate={!overviewPlan}
              onOpenFile={openPlanAttachmentInTabs}
              onOpenTicket={openTicketFromPlan}
            />
          </aside>
        )}
      {planMainObjectActive && scopedPlan && planTabStore && (
        <LazyMainObjectTabsPanel
          owner={{
            kind: "plan",
            id: scopedPlan.id,
            label: scopedPlan.name,
          }}
          store={planTabStore}
          open={planTabsPanelOpen}
          width={planPanelWidth}
          canvasWidth={planLayoutWidth}
          expanded={planTabsExpanded}
          onWidthChange={mainTabs.registry.setPanelWidth}
          returnTo={planTabsLayout.singlePane ? "Plan" : undefined}
          onToggleExpand={planTabsLayout.toggle}
          onRestoreExpanded={planTabsLayout.restore}
          onOpenPanel={planTabsLayout.openPanel}
        />
      )}
    </div>
  );

  return (
    <ReadingPlaceContext value={workspace.reading}>
      <Visibility hidden={hidden}>
        <div
          ref={workspaceRef}
          className="plan-workspace"
          hidden={hidden}
          data-plan={scopedPlan ? "" : undefined}
        >
          <MainObjectOwnerKeyContext.Provider value={planOwnerKey}>
            <MainObjectDocumentNavigationProvider
              openDocument={
                planMainObjectActive ? openPlanDocumentInTabs : null
              }
              activeDocumentId={activePlanDocumentId}
            >
              <WebLinkNavigationProvider
                onOpenInApp={
                  planMainObjectActive && scopedPlan && planTabStore
                    ? openPlanBrowserUrlInTabs
                    : null
                }
              >
                {planWorkspaceContent}
              </WebLinkNavigationProvider>
            </MainObjectDocumentNavigationProvider>
          </MainObjectOwnerKeyContext.Provider>
        </div>
      </Visibility>
    </ReadingPlaceContext>
  );
}
