import { useInboxTriage } from "./inbox-triage-context";
import { InboxTriageCard } from "./InboxTriageCard";
import { TicketAgentSession } from "./TicketAgent";
import { OverlayBoundary } from "@/components/ui/overlay-boundary";
import {
  memo,
  useCallback,
  useContext,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { EmptyState } from "@/components/ui/empty-state";
import { Kbd } from "@/components/ui/kbd";
import { AttachmentOpenInPane } from "@/features/attachments/attachment-place";
import {
  MainObjectAttachmentOpenerContext,
  MainObjectDetailsPopover,
  MainObjectOwnerKeyContext,
  MainObjectTabsPanel,
  clampTabsPanelWidth,
  mainObjectKey,
  useContainerWidth,
  useMainObjectDetailsState,
  useMainObjectPanelState,
  useMainObjectTabs,
  type MainObjectAttachmentOpener,
  type RecordClickOptions,
} from "@/features/tabs";
import { TicketHeader } from "@/features/tickets/TicketHeader";
import { TicketDetailsSidebar } from "@/features/tickets/TicketDetailsSidebar";
import { useBackLayer } from "@/lib/back-layers";
import { attachQuietScroll, attachSmartStickyRail } from "./detail-scroll";
import {
  ContextGraphNavigation,
  PlanNavigation,
} from "@/features/documents/navigation";
import { ReadingPlaceContext } from "./reading-place";
import { type Project, type Ticket } from "@/lib/api/client";
import { OpenTicket, useKnownTicket, useTicket } from "./open-ticket";
import { hasTicketDraft } from "./ticket-draft";
import { useDraftRecovery } from "@/lib/draft-recovery-context";
import { useMentionReadiness } from "./use-mention-readiness";
import type { MentionTarget } from "@/features/tickets/Backlinks";
import type {
  FollowedMention,
  TicketListPosition,
} from "@/features/tickets/useTicketWorkspace";
import type { Plan } from "@/lib/api/plans";
import { TicketPage } from "@/features/tickets/TicketPage";
import type { ReadReviewQueue } from "./use-ticket-review-decision";
import { usePageSwap } from "./use-page-swap";
import { useNarrowPane } from "./useNarrowPane";
type NoteTarget = { id: string; key: number };
type InboxTarget = { reference: string; id: string; key: number };

/** Hidden pages kept besides the selected one; any page holding a draft is kept too. */
const RECENT_PAGES = 3;
// Keeps the 232px smart-sticky rail on Tight 1024px windows (after the folded sidebar).
const TICKET_RAIL_MIN_WIDTH = 920;

/** Two ways to arrive at a note (the Inbox, a backlink); the later one wins. */
function newest(
  first: NoteTarget | null,
  second: NoteTarget | null,
): NoteTarget | null {
  if (first && second) return second.key >= first.key ? second : first;
  return first ?? second;
}

export function TicketDetails({
  selected,
  embedded = false,
  hidden = false,
  mention,
  inboxTarget,
  expanded,
  docked = false,
  onExpand,
  onReturn,
  setSelected,
  opened = [],
  onMentionReady,
  onClearMention,
  preview,
  projects,
  plans,
  position = null,
  onAdjacent,
  returnLabel,
  backTo,
  outsideResults = false,
  readReviewQueue,
  leaving = false,
  peek = false,
  besidePane = false,
}: {
  /**
   * A ticket opened beside the one being read: the full header, with the list
   * position but no Previous or Next, and a Back that closes the pane.
   */
  besidePane?: boolean;
  embedded?: boolean;
  outsideResults?: boolean;
  readReviewQueue?: ReadReviewQueue | undefined;
  /** The pane is fading out after the ticket closed: it takes no input. */
  leaving?: boolean;
  peek?: boolean;
  hidden?: boolean;
  /** The selected ticket's place in the visible list, across pages. */
  position?: TicketListPosition | null;
  /** The list's name, for the expanded view's return crumb. */
  returnLabel?: string;
  /** What the way back names, when it is not the list: the Flow or a Chat. */
  backTo?: string;
  /** Open the ticket before (-1) or after (1) the selected one in the list. */
  onAdjacent?: (direction: 1 | -1) => void;
  selected: string | null;
  /** The mention being followed, if any; the workspace clears it on navigation. */
  mention: FollowedMention | null;
  inboxTarget?: { reference: string; id: string; key: number } | null;
  expanded: boolean;
  docked?: boolean;
  onExpand: () => void;
  onReturn: () => void;
  setSelected: (value: string | null, mention?: MentionTarget) => void;
  /**
   * The tickets opened so far, least recently selected first. The selected
   * page, the three before it and any page with an unsaved draft stay mounted
   * (hidden unless selected); the others close and open again from the cache.
   */
  opened?: string[];
  /** The followed mention can be judged: the selected ticket's record is current. */
  onMentionReady: (reference: string) => void;
  /** The followed mention ends: the selected ticket moved to or from Trash. */
  onClearMention: () => void;
  /** A complete Ticket already read for the list, retained while its fresh read runs. */
  preview?: Ticket | undefined;
  projects: Project[];
  plans: Plan[];
}) {
  const besideHeadingId = useId();
  const headingId = besidePane ? besideHeadingId : "detail-heading";
  const triage = useInboxTriage();
  // Relationship links unmount their focused control. Keep keyboard navigation
  // on the selected reference without stealing focus from Previous/Next.
  useEffect(() => {
    if (
      selected &&
      (document.activeElement === document.body ||
        document.activeElement?.id === headingId)
    ) {
      document.getElementById(headingId)?.focus();
    }
  }, [selected, headingId]);
  const [boundary, setBoundary] = useState<HTMLElement | null>(null);
  const pane = useRef<HTMLElement>(null);
  const setPane = useCallback((node: HTMLElement | null) => {
    pane.current = node;
  }, []);
  const { width: layoutWidth, connect: connectWorkspace } =
    useContainerWidth<HTMLDivElement>();
  const setWorkspaceNode = useCallback(
    (node: HTMLDivElement | null) => {
      connectWorkspace(node);
      setBoundary(node);
    },
    [connectWorkspace],
  );
  const detailsId = useId();
  const detailsToggleRef = useRef<HTMLButtonElement>(null);
  const ticketMainActive =
    !embedded && !hidden && !besidePane && selected !== null;
  const mainTabs = useMainObjectTabs();
  const panelState = useMainObjectPanelState(mainTabs);
  const ticketTabStore = useMemo(
    () => (selected ? mainTabs.registry.forObject("ticket", selected) : null),
    [mainTabs.registry, selected],
  );
  const tabsPanelOpen = ticketMainActive && panelState.open;
  const panelWidth = clampTabsPanelWidth(panelState.width, layoutWidth);
  const ticketOwnerKey = selected ? mainObjectKey("ticket", selected) : null;
  const { detailsDocked, detailsOpen, toggleDetails, closeDetails } =
    useMainObjectDetailsState({
      canvasWidth: layoutWidth,
      tabsPanelOpen,
      panelWidth,
      defaultOpen: false,
      enabled: ticketMainActive,
      ownerKey: ticketOwnerKey,
    });
  const [tabsExpanded, setTabsExpanded] = useState(false);
  if ((!tabsPanelOpen || !ticketMainActive) && tabsExpanded) {
    setTabsExpanded(false);
  }
  useBackLayer(
    ticketMainActive && (tabsExpanded || (detailsOpen && detailsDocked)),
    () => {
      if (tabsExpanded) setTabsExpanded(false);
      else closeDetails();
    },
  );
  const openAttachmentInTabs = useCallback<MainObjectAttachmentOpener>(
    (attachment, options) => {
      if (!ticketTabStore) return;
      ticketTabStore.open(
        {
          kind: "attachment",
          title: attachment.display_name || attachment.original_filename,
          target: { id: attachment.id, initial: attachment },
        },
        options,
      );
    },
    [ticketTabStore],
  );
  const openAttachmentUriInTabs = useCallback(
    (uri: string, label: string | undefined) => {
      if (!ticketTabStore) return;
      const fallback = uri.split("/").filter(Boolean).pop() ?? "File";
      ticketTabStore.open({
        kind: "attachment",
        title: label?.trim() || fallback,
        target: { uri },
      });
    },
    [ticketTabStore],
  );
  const tabsRunningTerminal = Boolean(
    selected &&
    mainTabs.extensions.hasRunningTerminal?.({ kind: "ticket", id: selected }),
  );
  const narrowHeader = useNarrowPane(pane, 560);
  const compactHeader = useNarrowPane(pane, 481);
  const scroller = useRef<HTMLDivElement | null>(null);
  const [scrollerNode, setScrollerNode] = useState<HTMLDivElement | null>(null);
  const setScroller = useCallback((node: HTMLDivElement | null) => {
    scroller.current = node;
    setScrollerNode(node);
  }, []);
  useLayoutEffect(() => {
    if (!scrollerNode) return;
    const measureGutter = () => {
      // This borderless scroller reserves the same gutter on both sides.
      const gutter = `${(scrollerNode.offsetWidth - scrollerNode.clientWidth) / 2}px`;
      if (
        scrollerNode.style.getPropertyValue("--ticket-scrollbar-gutter") !==
        gutter
      )
        scrollerNode.style.setProperty("--ticket-scrollbar-gutter", gutter);
    };
    measureGutter();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measureGutter);
    observer.observe(scrollerNode);
    return () => observer.disconnect();
  }, [scrollerNode]);
  const smartStickyRef = useRef<{ sync: () => void } | null>(null);
  useEffect(() => {
    if (!scrollerNode) return;
    const stopQuiet = attachQuietScroll(scrollerNode);
    const sticky = attachSmartStickyRail(scrollerNode);
    smartStickyRef.current = sticky;
    return () => {
      smartStickyRef.current = null;
      stopQuiet();
      sticky.destroy();
    };
  }, [scrollerNode]);
  const place = useContext(ReadingPlaceContext);
  const narrow = useNarrowPane(scroller, TICKET_RAIL_MIN_WIDTH, true);
  useLayoutEffect(() => {
    smartStickyRef.current?.sync();
  }, [selected, expanded, narrow, hidden]);
  const [scrolledReference, setScrolledReference] = useState<string | null>(
    null,
  );
  // A ticket's graph is the one graph view, opened on its dependencies.
  const openGraph = useContext(ContextGraphNavigation);
  const showGraph = (reference: string | null) => {
    if (reference) openGraph?.(reference, { dependencies: true });
  };
  // Plain selection: it ends any mention being followed.
  const open = (reference: string | null) => setSelected(reference);
  const outerOpenPlan = useContext(PlanNavigation);
  const recordTabsEnabled = Boolean(
    ticketMainActive &&
    ticketTabStore &&
    mainTabs.extensions.stageRenderers?.record,
  );
  const openTicketReference = useCallback(
    (reference: string | null, options?: RecordClickOptions) => {
      if (!reference) {
        setSelected(null);
        return;
      }
      if (recordTabsEnabled && ticketTabStore) {
        if (options?.promote) {
          if (mainTabs.extensions.recordContext) {
            mainTabs.extensions.recordContext.onPromoteRecord({
              recordKind: "ticket",
              reference,
              ...(options.title && { title: options.title }),
            });
          } else {
            setSelected(reference);
          }
          return;
        }
        ticketTabStore.open(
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
    },
    [
      recordTabsEnabled,
      ticketTabStore,
      mainTabs.extensions.recordContext,
      setSelected,
    ],
  );
  const openPlanReference = useCallback(
    (planId: string, options?: RecordClickOptions) => {
      const planTitle =
        options?.title ??
        plans.find((item) => item.id === planId)?.name ??
        "Plan";
      if (recordTabsEnabled && ticketTabStore) {
        if (options?.promote) {
          if (mainTabs.extensions.recordContext) {
            mainTabs.extensions.recordContext.onPromoteRecord({
              recordKind: "plan",
              id: planId,
              title: planTitle,
            });
          } else {
            outerOpenPlan?.(planId, options);
          }
          return;
        }
        ticketTabStore.open(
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
      outerOpenPlan?.(planId, options);
    },
    [
      recordTabsEnabled,
      ticketTabStore,
      mainTabs.extensions.recordContext,
      outerOpenPlan,
      plans,
    ],
  );
  // The selected ticket's record, shared with its page; the header, the agent
  // session and the triage card sit above the pages and read it from here.
  const record = useTicket(selected);
  const ticket = record.value ?? undefined;
  useMentionReadiness({
    selected,
    mention,
    onReady: onMentionReady,
    onEnd: onClearMention,
  });
  const recovery = useDraftRecovery();
  const known = useKnownTicket();
  const recent = opened
    .filter((reference) => reference !== selected)
    .slice(-RECENT_PAGES);
  const kept = opened.filter((reference) => {
    if (reference === selected || recent.includes(reference)) return true;
    const id = known(reference)?.id;
    return id !== undefined && hasTicketDraft(recovery, id);
  });
  // A ticket closed a moment ago is still held on screen: it is not one to
  // move from, so reopening inside the close is not a swap.
  const swap = usePageSwap(leaving ? null : selected);
  const pages =
    selected && !kept.includes(selected) ? [...kept, selected] : kept;
  // Pages are memoized, so what they call is the same object on every render.
  const latest = useRef({
    open: openTicketReference,
    setSelected,
    onExpand,
  });
  useEffect(() => {
    latest.current = { open: openTicketReference, setSelected, onExpand };
  });
  const [pageActions] = useState<PageActions>(() => ({
    select: (reference, options) => latest.current.open(reference, options),
    mention: (target) => latest.current.setSelected(target.reference, target),
    expand: () => latest.current.onExpand(),
  }));
  const detailsSidebar =
    ticketMainActive && selected ? (
      <OpenTicket reference={selected} seed={preview}>
        <TicketDetailsSidebar
          projects={projects}
          plans={plans}
          select={openTicketReference}
          onNavigate={detailsDocked ? closeDetails : undefined}
        />
      </OpenTicket>
    ) : null;

  return (
    <div
      ref={setWorkspaceNode}
      className="main-object-workspace"
      hidden={hidden}
      inert={leaving}
      data-tabs-expanded={tabsExpanded ? "" : undefined}
    >
      <OverlayBoundary element={boundary}>
        <MainObjectOwnerKeyContext.Provider value={ticketOwnerKey}>
          <PlanNavigation.Provider
            value={recordTabsEnabled ? openPlanReference : outerOpenPlan}
          >
            <MainObjectAttachmentOpenerContext.Provider
              value={ticketMainActive ? openAttachmentInTabs : null}
            >
              <AttachmentOpenInPane.Provider
                value={ticketMainActive ? openAttachmentUriInTabs : null}
              >
                <section
                  ref={setPane}
                  className="ticket-detail main-object-main"
                  data-expanded={expanded || undefined}
                  data-beside-pane={besidePane || undefined}
                  data-empty={selected === null || undefined}
                  aria-labelledby={headingId}
                  inert={tabsExpanded || undefined}
                >
                  <TicketAgentSession
                    selected={selected}
                    record={record}
                    preview={preview}
                  >
                    {(agentLoading) => (
                      <>
                        <TicketHeader
                          headingId={headingId}
                          selected={selected}
                          ticket={ticket}
                          {...(embedded && { embedded })}
                          scrolled={
                            selected !== null && scrolledReference === selected
                          }
                          narrow={narrowHeader}
                          compact={compactHeader}
                          expanded={expanded}
                          peek={peek}
                          docked={docked}
                          onExpand={onExpand}
                          onReturn={onReturn}
                          onClose={() => open(null)}
                          {...(openGraph && {
                            onOpenGraph: () => showGraph(selected),
                          })}
                          position={position}
                          outsideResults={outsideResults}
                          projects={projects}
                          {...(returnLabel && { returnLabel })}
                          {...(backTo && { backTo })}
                          {...(onAdjacent && { onAdjacent })}
                          positionOnly={besidePane}
                          {...(ticketMainActive && {
                            detailsOpen,
                            detailsId,
                            detailsToggleRef,
                            onToggleDetails: toggleDetails,
                            tabsOpen: tabsPanelOpen,
                            tabsRunningTerminal,
                            onToggleTabs: () => mainTabs.registry.togglePanel(),
                          })}
                        />
                        <div
                          ref={setScroller}
                          className="detail-scroll q-scroll"
                          onScroll={(event) => {
                            const scroller = event.currentTarget;
                            const title = scroller.querySelector<HTMLElement>(
                              ".detail-content:not([hidden], [data-leaving]) .editor-title, .detail-content:not([hidden], [data-leaving]) .detail-title",
                            );
                            const titleBottom = title
                              ? title.getBoundingClientRect().bottom -
                                scroller.getBoundingClientRect().top +
                                scroller.scrollTop
                              : 0;
                            setScrolledReference(
                              scroller.scrollTop > titleBottom
                                ? selected
                                : null,
                            );
                            if (selected)
                              place?.remember(selected, scroller.scrollTop);
                          }}
                        >
                          {agentLoading && (
                            <span
                              className="sr-only"
                              role="status"
                              aria-label="Loading ticket agent context"
                            >
                              Loading agent context.
                            </span>
                          )}
                          <InboxTriageCard />
                          {selected === null && !triage?.selection && (
                            <EmptyState
                              size="hint"
                              title="Select a ticket to read it here"
                              footnote={
                                <>
                                  <Kbd>↑</Kbd>
                                  <Kbd>↓</Kbd> move <Kbd>Enter</Kbd> open
                                </>
                              }
                            />
                          )}
                          {pages.map((reference) => {
                            const suppressDecisionCard = Boolean(
                              triage?.selection?.kind === "entry" &&
                              triage.selection.entry.reference === reference &&
                              triage.selection.entry.kind === "status" &&
                              triage.selection.entry.to_value === "In review",
                            );
                            return (
                              <OpenedPage
                                key={reference}
                                reference={reference}
                                active={reference === selected}
                                reading={
                                  reference === selected && !hidden && !leaving
                                }
                                openFromPeek={
                                  peek ? pageActions.expand : undefined
                                }
                                rail={expanded && !narrow && !detailsOpen}
                                suppressDecisionCard={suppressDecisionCard}
                                hidden={hidden || reference !== selected}
                                swap={swap.swapped && reference === selected}
                                leaving={reference === swap.leaving}
                                seed={
                                  reference === selected ? preview : undefined
                                }
                                readReviewQueue={
                                  reference === selected
                                    ? readReviewQueue
                                    : undefined
                                }
                                projects={projects}
                                plans={plans}
                                inboxTarget={
                                  inboxTarget?.reference === reference
                                    ? inboxTarget
                                    : null
                                }
                                mention={
                                  mention?.reference === reference
                                    ? mention
                                    : null
                                }
                                actions={pageActions}
                              />
                            );
                          })}
                        </div>
                      </>
                    )}
                  </TicketAgentSession>
                  {ticketMainActive && detailsOpen && detailsDocked && (
                    <MainObjectDetailsPopover
                      id={detailsId}
                      open
                      onClose={closeDetails}
                      returnFocus={detailsToggleRef}
                    >
                      {detailsSidebar}
                    </MainObjectDetailsPopover>
                  )}
                </section>
                {ticketMainActive && detailsOpen && !detailsDocked && (
                  <aside
                    id={detailsId}
                    className="main-details-column"
                    data-details-column=""
                    aria-label="Ticket details"
                  >
                    {detailsSidebar}
                  </aside>
                )}
                {ticketMainActive && selected && ticketTabStore && (
                  <MainObjectTabsPanel
                    owner={{
                      kind: "ticket",
                      id: selected,
                      ...(ticket?.title && { label: ticket.title }),
                    }}
                    store={ticketTabStore}
                    open={tabsPanelOpen}
                    width={panelWidth}
                    canvasWidth={layoutWidth}
                    expanded={tabsExpanded}
                    onWidthChange={mainTabs.registry.setPanelWidth}
                    onToggleExpand={() =>
                      setTabsExpanded((current) => !current)
                    }
                    onRestoreExpanded={() => setTabsExpanded(false)}
                    onOpenPanel={() => mainTabs.registry.setPanelOpen(true)}
                  />
                )}
              </AttachmentOpenInPane.Provider>
            </MainObjectAttachmentOpenerContext.Provider>
          </PlanNavigation.Provider>
        </MainObjectOwnerKeyContext.Provider>
      </OverlayBoundary>
    </div>
  );
}

type PageActions = {
  select: (reference: string | null, options?: RecordClickOptions) => void;
  mention: (target: MentionTarget) => void;
  expand: () => void;
};

/**
 * One opened Ticket's page. It renders again only when its own inputs change,
 * not for the other pages or for the header above them.
 */
const OpenedPage = memo(function OpenedPage({
  reference,
  active,
  reading,
  openFromPeek,
  rail,
  suppressDecisionCard,
  hidden,
  swap,
  leaving,
  seed,
  projects,
  plans,
  readReviewQueue,
  inboxTarget,
  mention,
  actions,
}: {
  reference: string;
  active: boolean;
  reading: boolean;
  openFromPeek: (() => void) | undefined;
  rail: boolean;
  suppressDecisionCard: boolean;
  hidden: boolean;
  swap: boolean;
  leaving: boolean;
  seed: Ticket | undefined;
  projects: Project[];
  plans: Plan[];
  readReviewQueue: ReadReviewQueue | undefined;
  /** The Inbox note to show, when it is on this page. */
  inboxTarget: InboxTarget | null;
  /** The mention being followed, when it is on this page. */
  mention: FollowedMention | null;
  actions: PageActions;
}) {
  return (
    <OpenTicket reference={reference} seed={seed} hidden={hidden}>
      <TicketPage
        active={active}
        reading={reading}
        openFromPeek={openFromPeek}
        rail={rail}
        suppressDecisionCard={suppressDecisionCard}
        swap={swap}
        leaving={leaving}
        projects={projects}
        plans={plans}
        readReviewQueue={readReviewQueue}
        select={actions.select}
        noteTarget={newest(
          inboxTarget,
          mention?.noteId ? { id: mention.noteId, key: mention.key } : null,
        )}
        mention={mention && !mention.noteId && mention.ready ? mention : null}
        onMention={actions.mention}
      />
    </OpenTicket>
  );
});
