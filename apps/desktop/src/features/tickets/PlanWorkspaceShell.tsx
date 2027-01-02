import { MainObjectOpeners } from "@/features/artifacts/chat/MainObjectOpeners";
import {
  OpenTicketBeside,
  TicketNavigation,
} from "@/features/tickets/navigation";
import { useBackLayer } from "@/lib/back-layers";
import { useSteady } from "@/lib/steady";
import { StatusLineRegion } from "@/components/ui/status-line";
import { LazyTicketDetails } from "@/features/tickets/LazyTicketDetails";
import {
  useCallback,
  useContext,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type Dispatch,
  type SetStateAction,
} from "react";
import { cn } from "cn";
import { setPreference, usePreferences } from "@/lib/preferences";
import { AttachmentOpenInPane } from "@/features/attachments/attachment-place";
import { PlanNavigation } from "@/features/documents/navigation";
import { lazyView } from "@/app/lazy-view";
import { PlanEmptyState } from "@/features/plans/PlanEmptyState";
import { PlanHeader, type PlanMode } from "@/features/plans/PlanHeader";
import { usePlanHeaderState } from "@/features/plans/usePlanHeaderState";
import { PlanSideContext } from "@/features/discussions/plan-side";
import {
  PlanOverview,
  type PlanOverviewPane,
} from "@/features/plans/PlanOverview";
import { usePlanLastLook } from "@/features/plans/plan-last-look";
import { overviewWork as projectOverviewWork } from "@/features/plans/plan-overview-work";
import { usePlanView } from "@/features/plans/usePlanView";
import {
  DETAILS_COLUMN_WIDTH,
  MIN_MAIN_WIDTH,
  clampTabsPanelWidth,
  mainObjectKey,
} from "@/features/tabs/tabs-storage";
import { MainObjectDetailsPopover } from "@/features/tabs/MainObjectDetailsPopover";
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
import { useVisited } from "@/hooks/use-visited";
import { useNarrowPane } from "@/features/tickets/useNarrowPane";
import {
  usePaneMotion,
  type PaneMode,
} from "@/features/tickets/use-pane-motion";
import { ReadingPlaceContext } from "@/features/tickets/reading-place";
import {
  applyBoardScroll,
  isBoardColumnUnavailable,
} from "@/features/tickets/ticket-board-scroll";
import {
  markProgrammaticScroll,
  watchManualScroll,
} from "@/features/tickets/reveal-after-layout";
import { TicketDetailPane } from "@/features/tickets/TicketDetailPane";
import { useFiltersMenu } from "@/features/tickets/filters-menu";
import {
  PlanListControls,
  TicketListPane,
} from "@/features/tickets/TicketListPane";
import { LazySplitTicketWorkspace } from "@/features/tickets/LazySplitTicketWorkspace";
import type { TicketWorkspaceViewProps } from "@/features/tickets/TicketWorkspaceView";
import type { Plan } from "@/lib/api/plans";
import { Visibility } from "@/lib/workspace-reads";
import "@/features/tabs/main-object-layout.css";
import "@/features/tickets/ticket-pane-motion.css";

const PlanDetailsSidebar = lazyView(() =>
  import("@/features/plans/PlanDetailsSidebar").then(
    (module) => module.PlanDetailsSidebar,
  ),
);
const PlanFlow = lazyView(() =>
  import("@/features/plans/PlanFlow").then((module) => module.PlanFlow),
);

const STACK_MIN_WIDTH = 880;
const BESIDE_THREE_MIN_WIDTH = 1180;
const LIST_PANEL_STYLE = {
  flex: "1 1 0",
  minWidth: 0,
  display: "flex",
  flexDirection: "column",
} as const;

export function PlanWorkspaceShell({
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
  projectNotice,
  scopedPlan,
  overviewPanes,
  setOverviewPanes,
}: TicketWorkspaceViewProps & {
  scopedPlan: Plan;
  overviewPanes: Record<string, PlanOverviewPane>;
  setOverviewPanes: Dispatch<SetStateAction<Record<string, PlanOverviewPane>>>;
}) {
  const { selected, setSelected, clearMention, expanded, setExpanded } =
    workspace;
  const displayedSelection = selected;

  useEffect(() => {
    if (hidden) clearMention();
  }, [hidden, clearMention]);

  const { openTickets } = usePreferences();
  const [narrowDetail, setNarrowDetail] = useState(false);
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

  const narrow = useNarrowPane(workspaceRef, STACK_MIN_WIDTH);
  const roomForThree = !useNarrowPane(workspaceRef, BESIDE_THREE_MIN_WIDTH);
  const planScope = scopedPlan.id;
  const reportPlanActivity = usePlanLastLook(hidden ? "" : planScope);
  const { planView, setPlanView, overviewScroll } = workspace;

  useEffect(() => {
    if (!workspace.navigation.plan) return;
    for (
      let node: HTMLElement | null = listRef.current;
      node && !node.classList.contains("ticket-workspace");
      node = node.parentElement
    )
      node.scrollTop = 0;
    const overview = listRef.current?.querySelector(".plan-overview-scroll");
    if (overview) overview.scrollTop = overviewScroll();
  }, [workspace.navigation, overviewScroll]);

  const { loading, settleScroll, boardScroll, rememberScroll } = workspace;
  const boardLoading =
    workspace.layout === "board" &&
    workspace.board.columns.some((column) => column.loading);
  const savedBoardLimits = boardScroll()?.limits;
  const boardUnavailableKey =
    workspace.layout === "board"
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

  const planState = usePlanView(planScope, workspace.keepArchivedPlan);
  const filtersMenu = useFiltersMenu();
  const dependenciesOpen = planView === "dependencies";
  const overviewPlan = planView === "overview" ? scopedPlan : undefined;
  const ticketLayout =
    overviewPlan || dependenciesOpen ? "list" : workspace.layout;
  const board = ticketLayout === "board";
  const overviewView = overviewPlan ? planState.view : null;
  const overviewWork = useMemo(
    () => (overviewView ? projectOverviewWork(overviewView) : null),
    [overviewView],
  );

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
      workspace.setPlanLayout(mode);
      setPlanView("tickets");
      setNarrowDetail(!narrow && selected !== null);
      if (!setPreference("ticketLayout", mode))
        workspace.setError(
          "Could not remember ticket layout. Check local storage and try again.",
        );
    }
  };

  const splitMode = dependenciesOpen
    ? "flow"
    : ticketLayout === "list"
      ? "plan"
      : ticketLayout;
  const focusPane = useRef<"detail" | { reference: string | null } | null>(
    null,
  );
  const listless = Boolean(dependenciesOpen) && selected !== null;
  const backTo = dependenciesOpen && selected !== null ? "Flow" : undefined;
  const boardScrollLeft = useRef<number | null>(null);
  const overviewTrigger = useRef<{
    reference: string;
    element: HTMLElement;
  } | null>(null);

  useLayoutEffect(() => {
    if (focusPane.current === "detail")
      document.getElementById("detail-heading")?.focus();
    if (focusPane.current && focusPane.current !== "detail") {
      const { reference } = focusPane.current;
      const boardEl =
        listRef.current?.querySelector<HTMLElement>(".ticket-board");
      if (boardEl && boardScrollLeft.current !== null)
        boardEl.scrollLeft = boardScrollLeft.current;
      if (dependenciesOpen) {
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

  const mode: PaneMode = !displayedSelection
    ? "closed"
    : expanded
      ? "expanded"
      : "split";
  const [besideTicket, setBesideTicket] = useState<string | null>(null);
  if (besideTicket !== null && (!selected || besideTicket === selected))
    setBesideTicket(null);
  const canOpenBeside =
    (mode === "split" || mode === "expanded") && !narrow && !hidden;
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

  const { arrival, leaving } = usePaneMotion(mode);
  const detailLeaving = leaving?.pane === "detail";
  const peek =
    board &&
    !narrow &&
    !expanded &&
    !besideOpen &&
    (selected !== null || (detailLeaving && leaving.from === "split"));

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
        (listless && event.key !== "Escape") ||
        event.defaultPrevented ||
        event.metaKey ||
        event.ctrlKey ||
        event.altKey ||
        event.isComposing ||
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
  useLayoutEffect(() => {
    if (!displayedSelection && expanded) setExpanded(false);
  }, [displayedSelection, expanded, setExpanded]);

  const [previousNavigation, setPreviousNavigation] = useState(
    workspace.navigation,
  );
  if (previousNavigation !== workspace.navigation) {
    setPreviousNavigation(workspace.navigation);
    if (!selectionChanged) setNarrowDetail(false);
  }
  const [seenFullWidthRequest, setSeenFullWidthRequest] =
    useState(fullWidthRequest);
  if (seenFullWidthRequest !== fullWidthRequest) {
    setSeenFullWidthRequest(fullWidthRequest);
    if (planView === "dependencies") setPlanView("overview");
    setNarrowDetail(true);
    setExpanded(true);
  }

  const besideList = mode === "split" && !narrow && !board;
  const narrowTicket = Boolean(displayedSelection) && narrow && narrowDetail;
  const ticketPaneVisible =
    !hidden && !overviewPlan && !dependenciesOpen && !expanded && !narrowTicket;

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
              if (
                content.childElementCount !== rowCount ||
                resizeAloneReachedOffset
              )
                stopRestoring();
              else if (grew && restore() !== null) cleanup();
            })
          : null;
      const unwatch = watchManualScroll([rows], stopRestoring, {
        scrollKeys: ["PageUp", "PageDown"],
      });
      function cleanup() {
        unwatch();
        observer?.disconnect();
        observer = null;
      }
      if (content && observer) {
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

  const planHeaderState = usePlanHeaderState(scopedPlan.id);
  const planMainObjectActive = Boolean(!hidden && !selected && !besideList);
  const mainTabs = useMainObjectTabs();
  const sharedPanel = useMainObjectPanelState(mainTabs);
  const planTabStore = useMemo(
    () => mainTabs.registry.forOwner({ kind: "plan", id: scopedPlan.id }),
    [mainTabs.registry, scopedPlan.id],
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
  const planOwnerKey = mainObjectKey("plan", scopedPlan.id);
  const {
    detailsDocked: planDetailsDocked,
    detailsOpen: planDetailsOpen,
    toggleDetails: togglePlanDetails,
    closeDetails: closePlanDetails,
  } = useMainObjectDetailsState({
    canvasWidth: planLayoutWidth,
    tabsPanelOpen: planTabsPanelOpen,
    panelWidth: planPanelWidth,
    defaultOpen: planLayoutWidth > 0,
    enabled: planMainObjectActive,
    ownerKey: planOwnerKey,
    minWidth: MIN_MAIN_WIDTH + DETAILS_COLUMN_WIDTH,
  });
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
    planMainObjectActive && mainTabs.extensions.stageRenderers?.record,
  );
  const openTicketFromPlan = useCallback(
    (reference: string, options?: RecordClickOptions) => {
      if (planRecordTabsEnabled) {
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
      if (planRecordTabsEnabled) {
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
      planTabStore.open(
        {
          kind: "attachment",
          title: attachment.display_name || attachment.original_filename,
          target: { id: attachment.id, initial: attachment },
          ...(options?.compare && { compare: Date.now() }),
        },
        options,
      );
    },
    [planTabStore],
  );
  const openPlanAttachmentUriInTabs = useCallback(
    (uri: string, label: string | undefined) => {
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
      openBrowserTab(planTabStore, url);
    },
    [planTabStore],
  );
  const openPlanDocumentInTabs = useCallback<MainObjectDocumentOpener>(
    (documentId, options) => {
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
    planTabStore.subscribe,
    planTabStore.snapshot,
  );
  const activePlanTicketRef = useMemo(() => {
    if (!planTabsPanelOpen || !planTabSnapshot) return null;
    const activeKey = planTabSnapshot.active ?? planTabSnapshot.open[0]?.key;
    const activeTab = planTabSnapshot.open.find((tab) => tab.key === activeKey);
    return activeTab?.kind === "record" && activeTab.recordKind === "ticket"
      ? (activeTab.reference ?? activeTab.id)
      : null;
  }, [planTabSnapshot, planTabsPanelOpen]);
  const flowTicketTabOwner = useRef<typeof planTabStore | null>(null);
  useLayoutEffect(() => {
    const previousOwner = flowTicketTabOwner.current;
    flowTicketTabOwner.current =
      dependenciesOpen && activePlanTicketRef ? planTabStore : null;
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
    mainTabs.extensions.hasRunningTerminal?.({
      kind: "plan",
      id: scopedPlan.id,
    }),
  );

  const planHeader = (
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

  const detailBackTo = backTo ?? (expanded ? wayBack?.name : undefined);
  const detailPane = (
    <TicketDetailPane
      workspace={workspace}
      hidden={false}
      beside={listless}
      {...(detailBackTo && { backTo: detailBackTo })}
      leaving={detailLeaving}
      peek={peek}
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
        if (expanded && wayBack) return wayBack.back();
        setExpanded(false);
        setNarrowDetail(false);
        focusPane.current = { reference: selected };
      }}
      onSelect={(value, mention) => {
        if (value === null) focusPane.current = { reference: selected };
        if (value) workspace.open(value, mention);
        else setSelected(value, mention);
      }}
    />
  );

  const planBoardEmpty =
    planState.view?.members.length === 0 ? (
      <PlanEmptyState
        view={planState.view}
        onAdd={() => planState.setAdding(true)}
      />
    ) : undefined;

  const listContent = overviewPlan ? (
    <PlanSideContext value={planSide}>
      <PlanOverview
        key={overviewPlan.id}
        plan={overviewPlan}
        plans={workspace.plans}
        state={planState}
        work={overviewWork}
        projects={workspace.projects}
        paneRef={listRef}
        activityVisible={!expanded && !(narrow && narrowDetail)}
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
        <div className="plan-flow-pane" data-beside={besideList || undefined}>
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
        hidden={Boolean(dependenciesOpen)}
        navigator={activePlanTicketRef !== null && !planTabsExpanded}
        visible={!hidden && !dependenciesOpen && !expanded && !narrowTicket}
        {...(coldStartSkeleton !== undefined && { coldStartSkeleton })}
        {...(holdColdSkeleton !== undefined && { holdColdSkeleton })}
        {...(onColdStartSkeletonDone && { onColdStartSkeletonDone })}
        workspace={workspace}
        bulk={bulk}
        listRef={listRef}
        planState={planState}
        planBoardEmpty={planBoardEmpty}
        projectNotice={projectNotice}
        filtersMenu={filtersMenu}
        {...(planRecordTabsEnabled && {
          selectedOverride: activePlanTicketRef,
        })}
        planHeader={besideList && !dependenciesOpen ? planHeader : null}
        onCreate={onCreate}
        onOpen={(reference, options) => {
          if (planRecordTabsEnabled) {
            openTicketFromPlan(reference, options);
            return;
          }
          if (workspace.layout === "board")
            boardScrollLeft.current =
              listRef.current?.querySelector(".ticket-board")?.scrollLeft ?? 0;
          setSelected(reference);
          setNarrowDetail(true);
          if (narrow || board) focusPane.current = "detail";
          else if (!board && openTickets === "expanded") {
            setExpanded(true);
            focusPane.current = "detail";
          }
        }}
      />
    </>
  );

  const detailContent = (
    <OpenTicketBeside.Provider
      value={
        canOpenBeside && selected
          ? (reference) =>
              reference === selected ? undefined : setBesideTicket(reference)
          : null
      }
    >
      {detailPane}
    </OpenTicketBeside.Provider>
  );

  const besideContent =
    besideOpen && besideTicket ? (
      <StatusLineRegion>
        <LazyTicketDetails
          key={besideTicket}
          besidePane
          selected={besideTicket}
          mention={null}
          expanded={false}
          onExpand={() => {
            const reference = besideTicket;
            setBesideTicket(null);
            workspace.open(reference);
            setExpanded(true);
            focusPane.current = "detail";
          }}
          onReturn={() => setBesideTicket(null)}
          setSelected={(reference) => setBesideTicket(reference)}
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
    ) : null;

  const splitMounted = useVisited(
    Boolean(displayedSelection || besideOpen || detailLeaving),
  );

  return (
    <ReadingPlaceContext value={workspace.reading}>
      <Visibility hidden={hidden}>
        <div
          ref={workspaceRef}
          className="plan-workspace"
          hidden={hidden}
          data-plan=""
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
                  planMainObjectActive ? openPlanBrowserUrlInTabs : null
                }
              >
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
                        planRecordTabsEnabled
                          ? openTicketFromPlan
                          : outerTicketNavigation
                      }
                    >
                      <PlanNavigation.Provider
                        value={
                          planRecordTabsEnabled
                            ? openPlanFromPlan
                            : outerPlanNavigation
                        }
                      >
                        <MainObjectOpeners
                          value={
                            planMainObjectActive
                              ? openPlanAttachmentInTabs
                              : null
                          }
                          tabs={planMainObjectActive ? planTabStore : null}
                          onOpenPanel={() =>
                            mainTabs.registry.setPanelOpen(true)
                          }
                        >
                          <AttachmentOpenInPane.Provider
                            value={
                              planMainObjectActive
                                ? openPlanAttachmentUriInTabs
                                : null
                            }
                          >
                            {!besideList && !narrowTicket && (
                              <div className="contents">{planHeader}</div>
                            )}
                            {splitMounted ? (
                              <LazySplitTicketWorkspace
                                workspaceRef={workspaceRef}
                                hidden={hidden}
                                narrow={narrow}
                                board={board}
                                inboxMode={false}
                                dependenciesOpen={dependenciesOpen}
                                expanded={expanded}
                                narrowDetail={narrowDetail}
                                displayedSelection={displayedSelection}
                                selected={selected}
                                peek={peek}
                                chatBeside={false}
                                besideOpen={besideOpen}
                                besideLayout={besideLayout}
                                splitMode={splitMode}
                                mode={mode}
                                arrival={arrival}
                                leaving={leaving}
                                listContent={listContent}
                                detailContent={detailContent}
                                besideContent={besideContent}
                              />
                            ) : (
                              <div
                                className={cn(
                                  "ticket-workspace",
                                  board && "board-layout",
                                  "unselected",
                                )}
                                data-narrow={narrow || undefined}
                                hidden={hidden}
                              >
                                <div id="list" style={LIST_PANEL_STYLE}>
                                  <div style={{ display: "contents" }}>
                                    {listContent}
                                  </div>
                                </div>
                                <div id="detail">{detailContent}</div>
                              </div>
                            )}
                          </AttachmentOpenInPane.Provider>
                        </MainObjectOpeners>
                      </PlanNavigation.Provider>
                    </TicketNavigation.Provider>
                    {planMainObjectActive &&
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
                  {planMainObjectActive && (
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
              </WebLinkNavigationProvider>
            </MainObjectDocumentNavigationProvider>
          </MainObjectOwnerKeyContext.Provider>
        </div>
      </Visibility>
    </ReadingPlaceContext>
  );
}
