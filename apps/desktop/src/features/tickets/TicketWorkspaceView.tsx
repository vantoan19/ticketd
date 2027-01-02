import { useInboxTriage, triageId } from "./inbox-triage-context";
import {
  BesideTicket,
  OpenTicketBeside,
  TicketNavigation,
} from "@/features/tickets/navigation";
import { useBackLayer } from "@/lib/back-layers";
import { StatusLineRegion } from "@/components/ui/status-line";
import { LazyTicketDetails } from "@/features/tickets/LazyTicketDetails";
import {
  Suspense,
  lazy,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";
import { cn } from "cn";
import { lazyView } from "@/app/lazy-view";
import { useVisited } from "@/hooks/use-visited";
import type { PlanOverviewPane } from "@/features/plans/PlanOverview";
import { usePreferences } from "@/lib/preferences";
import { useSteady } from "@/lib/steady";
import { preloadPlansLazy } from "@/lib/api/plans";
import { useNarrowPane } from "@/features/tickets/useNarrowPane";
import {
  usePaneMotion,
  type PaneMode,
} from "@/features/tickets/use-pane-motion";
import "@/features/tabs/main-object-layout.css";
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
import { TicketDetailPane } from "@/features/tickets/TicketDetailPane";
import { TicketListPane } from "@/features/tickets/TicketListPane";
import { LazySplitTicketWorkspace } from "@/features/tickets/LazySplitTicketWorkspace";
import type { BulkEdit } from "@/features/tickets/useBulkEdit";
import type { TicketWorkspace } from "@/features/tickets/useTicketWorkspace";
import { Visibility } from "@/lib/workspace-reads";

const ChatDetail = lazy(() =>
  import("@/features/chats/ChatDetail").then((module) => ({
    default: module.ChatDetail,
  })),
);

export const LazyPlanWorkspaceShell = lazyView(() =>
  Promise.all([import("./PlanWorkspaceShell"), preloadPlansLazy()]).then(
    ([module]) => module.PlanWorkspaceShell,
  ),
);

/** Split mode is measured on the content panel; below 880px the ticket replaces its list. */
const STACK_MIN_WIDTH = 880;
/** The width that fits the list and two tickets (300 + 2 x 440); narrower, the list steps aside. */
const BESIDE_THREE_MIN_WIDTH = 1180;
const LIST_PANEL_STYLE = {
  flex: "1 1 0",
  minWidth: 0,
  display: "flex",
  flexDirection: "column",
} as const;

const portalSavedFocus = new WeakMap<HTMLElement, HTMLElement>();

/**
 * Attaches a persistent portal host into the active list slot so switching
 * from the unselected shell to `SplitTicketWorkspace` never unmounts
 * `TicketListPane`, preserving DOM identity, focus targets, and scroll offset.
 */
function PortalSlot({ host }: { host: HTMLElement }) {
  const slotRef = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const slot = slotRef.current;
    if (!slot) return;
    const scroller = host.querySelector<HTMLElement>(".ticket-scroll");
    const savedTop = scroller?.scrollTop ?? 0;
    const savedLeft = scroller?.scrollLeft ?? 0;
    const focused =
      (document.activeElement instanceof HTMLElement &&
        host.contains(document.activeElement) &&
        document.activeElement) ||
      portalSavedFocus.get(host) ||
      null;
    portalSavedFocus.delete(host);
    if (host.parentElement !== slot) {
      slot.appendChild(host);
    }
    if (
      focused &&
      host.contains(focused) &&
      document.activeElement !== focused
    ) {
      focused.focus({ preventScroll: true });
    }
    if (scroller && (savedTop || savedLeft)) {
      scroller.scrollTop = savedTop;
      scroller.scrollLeft = savedLeft;
      markProgrammaticScroll(scroller);
    }
    return () => {
      if (
        document.activeElement instanceof HTMLElement &&
        host.contains(document.activeElement)
      ) {
        portalSavedFocus.set(host, document.activeElement);
      }
    };
  }, [host]);
  return <div ref={slotRef} style={{ display: "contents" }} />;
}

export type TicketWorkspaceViewProps = {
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
  onCreate: (
    trigger: HTMLButtonElement,
    status?: string,
    type?: string | null,
  ) => void;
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
};

/**
 * Arranges the list and detail panes and the split, expanded, and narrow
 * modes between them, including where focus lands when the mode changes.
 */
export function TicketWorkspaceView(props: TicketWorkspaceViewProps) {
  const [overviewPanes, setOverviewPanes] = useState<
    Record<string, PlanOverviewPane>
  >({});
  const planScope =
    !props.inbox && !props.workspace.trash
      ? props.workspace.navigation.plan
      : "";
  const scopedPlan = planScope
    ? props.workspace.plans.find((item) => item.id === planScope)
    : undefined;
  if (scopedPlan) {
    return (
      <LazyPlanWorkspaceShell
        {...props}
        scopedPlan={scopedPlan}
        overviewPanes={overviewPanes}
        setOverviewPanes={setOverviewPanes}
      />
    );
  }
  return <TicketOnlyWorkspaceView {...props} />;
}

function TicketOnlyWorkspaceView({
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
}: TicketWorkspaceViewProps) {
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
  const listRef = useRef<HTMLElement>(null);
  const workspaceRef = useRef<HTMLDivElement>(null);
  // The content panel’s width, not the window’s: collapsing the sidebar gives it back.
  const narrow = useNarrowPane(workspaceRef, STACK_MIN_WIDTH);
  const roomForThree = !useNarrowPane(workspaceRef, BESIDE_THREE_MIN_WIDTH);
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
  const ticketLayout = workspace.layout;
  const board = ticketLayout === "board" && !inboxMode;
  const splitMode = inboxMode ? "inbox" : ticketLayout;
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
  const listless = chatBeside;
  const backTo =
    triage?.selection?.kind === "chat" && chatBeside
      ? triage.selection.chat.title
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
  const [listHost] = useState<HTMLDivElement>(() => {
    const el = document.createElement("div");
    el.style.display = "contents";
    return el;
  });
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
      const boardEl =
        listRef.current?.querySelector<HTMLElement>(".ticket-board");
      if (boardEl && boardScrollLeft.current !== null)
        boardEl.scrollLeft = boardScrollLeft.current;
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
    workspace.layout === "board" ? null : workspace.positionFor(besideTicket);
  const besideOutsideResults =
    besideOpen &&
    !besidePosition &&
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

  // The document owns J/K and Escape unless editing or an overlay owns them.
  const onWorkspaceKey = useSteady((event: KeyboardEvent) => {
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
    else if (event.key === "Escape" && chatBeside) closeBeside();
    else if (event.key === "Escape") {
      focusPane.current = { reference: selected };
      setSelected(null);
    } else workspace.openAdjacent(event.key === "j" ? 1 : -1);
  });
  useEffect(() => {
    if (!selected || hidden) return;
    window.addEventListener("keydown", onWorkspaceKey);
    return () => window.removeEventListener("keydown", onWorkspaceKey);
  }, [selected, hidden, onWorkspaceKey]);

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
    setNarrowDetail(true);
    setExpanded(true);
  }

  const narrowTicket = Boolean(displayedSelection) && narrow && narrowDetail;
  const ticketPaneVisible = !hidden && !inboxMode && !expanded && !narrowTicket;
  const splitMounted = useVisited(
    Boolean(displayedSelection || besideOpen || detailLeaving),
  );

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
                  if (expanded) setExpanded(false);
                  else triage.choose(null);
                }}
                onClose={() => triage.choose(null)}
                focusRequest={!chatBeside}
                onRequestsAnswered={() => {
                  // The answered row can leave before or after the reply arrives.
                  workspaceRef.current
                    ?.querySelector<HTMLElement>("#inbox-heading")
                    ?.focus({ preventScroll: true });
                }}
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
      expanded={expanded}
      inboxTarget={inboxTarget}
      onExpand={() => {
        setExpanded(true);
        focusPane.current = "detail";
      }}
      onReturn={() => {
        if (chatBeside && !expanded) return closeBeside();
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

  const listContent = inbox ?? (
    <TicketListPane
      visible={!hidden && !expanded && !narrowTicket}
      navigator={false}
      {...(coldStartSkeleton !== undefined && { coldStartSkeleton })}
      {...(holdColdSkeleton !== undefined && { holdColdSkeleton })}
      {...(onColdStartSkeletonDone && { onColdStartSkeletonDone })}
      workspace={workspace}
      bulk={bulk}
      listRef={listRef}
      projectNotice={projectNotice}
      onCreate={onCreate}
      onOpen={(reference) => {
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
  );

  const detailContent = inboxMode ? (
    <div
      className="inbox-detail"
      data-beside={
        chatBeside ? (narrow || expanded ? "stacked" : "split") : undefined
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

  const listSlot = <PortalSlot host={listHost} />;

  return (
    <ReadingPlaceContext value={workspace.reading}>
      <Visibility hidden={hidden}>
        {createPortal(listContent, listHost)}
        <div ref={workspaceRef} className="plan-workspace" hidden={hidden}>
          <div className="main-object-workspace">
            <div className="main-object-main">
              {splitMounted ? (
                <LazySplitTicketWorkspace
                  workspaceRef={workspaceRef}
                  hidden={hidden}
                  narrow={narrow}
                  board={board}
                  inboxMode={inboxMode}
                  dependenciesOpen={false}
                  expanded={expanded}
                  narrowDetail={narrowDetail}
                  displayedSelection={displayedSelection}
                  selected={selected}
                  peek={peek}
                  chatBeside={chatBeside}
                  besideOpen={besideOpen}
                  besideLayout={besideLayout}
                  splitMode={splitMode}
                  mode={mode}
                  arrival={arrival}
                  leaving={leaving}
                  listContent={listSlot}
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
                    <div style={{ display: "contents" }}>{listSlot}</div>
                  </div>
                  <div id="detail">{detailContent}</div>
                </div>
              )}
            </div>
          </div>
        </div>
      </Visibility>
    </ReadingPlaceContext>
  );
}
