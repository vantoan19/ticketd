import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ComponentProps,
  type RefObject,
  type ReactNode,
} from "react";
import { m } from "motion/react";
import { Presence } from "@/components/ui/motion";
import { blur, exitTransition } from "@/lib/motion-tokens";
import { EmptyState } from "@/components/ui/empty-state";
import { Kbd } from "@/components/ui/kbd";
import { ariaKeyShortcuts, shortcutLabel } from "@/lib/shortcuts";
import { FailureDetails, FailureState } from "@/components/ui/failure-alert";
import { WaitingGate } from "@/components/ui/waiting";
import { Button } from "@/components/ui/button";
import { Pager } from "@/components/ui/pager";
import { Count } from "@/components/ui/count";
import { IconButton } from "@/components/ui/icon-button";
import { Badge } from "@/components/ui/badge";
import { useProjectLifecycle } from "@/features/projects/useProjectLifecycle";
import { PaneHeader, PaneHeaderButton } from "@/components/ui/list-header";
import { StatusLineRegion } from "@/components/ui/status-line";
import {
  useStatusLine,
  useStatusLineInset,
} from "@/components/ui/use-status-line";
import { HiddenContext } from "@/lib/workspace-reads";
import { emptyCopy } from "@/lib/empty-copy";
import { noun } from "@/lib/format";
import type { PlanViewState } from "@/features/plans/usePlanView";
import { describeFailure } from "@/lib/api/describe-failure";
import { plansClient } from "@/lib/api/plans";
import { allowRemoval } from "@/lib/removal-guard";
import { lazyView } from "@/app/lazy-view";
import { useVisited } from "@/hooks/use-visited";
import { LazyTicketContextMenuBody } from "@/features/tickets/TicketContextTarget";
import { LazyMarkDuplicateDialog } from "@/features/tickets/LazyPickers";
import { TicketFilters } from "@/features/tickets/TicketFilters";
import { useListCascade } from "@/features/tickets/use-list-cascade";
import {
  useFiltersMenu,
  type FiltersMenuState,
} from "@/features/tickets/filters-menu";
import { TicketList } from "@/features/tickets/TicketList";
import { LazyTicketBoard } from "./LazyTicketBoard";
import { TicketLayoutAnchor } from "./TicketLayoutAnchor";
import { BoardUnlocks } from "./BoardUnlocks";
import {
  markProgrammaticScroll,
  watchManualScroll,
} from "./reveal-after-layout";
import type { DisplayGroupingChoice } from "./DisplayMenuContent";
import { DisplayMenu } from "@/features/tickets/DisplayMenu";
import { withWorkspaceFields } from "./fields";
import { useWorkspaceFieldColumns } from "./workspace-fields";
import { setPlanListDone, usePreferences } from "@/lib/preferences";
import { TicketRowsSkeleton } from "@/features/tickets/TicketRowsSkeleton";
import type { RecordClickOptions } from "@/features/tabs/record-tab-navigation";
import type { BulkEdit } from "@/features/tickets/useBulkEdit";
import type { BrowseTicket } from "@/lib/api/client";
import {
  PAGE_SIZE,
  type TicketWorkspace,
} from "@/features/tickets/useTicketWorkspace";

const EMPTY_SELECTION: string[] = [];

const LazyBulkControls = lazyView(() =>
  import("@/features/tickets/BulkControls").then(
    (module) => module.BulkControls,
  ),
);
const LazySourceFilter = lazyView(() =>
  import("@/features/tickets/SourceFilter").then(
    (module) => module.SourceFilter,
  ),
);
const LazySourceRefresh = lazyView(() =>
  import("@/features/tickets/SourceFilter").then(
    (module) => module.SourceRefresh,
  ),
);

type Props = Parameters<typeof TicketListBody>[0];

/**
 * The list header, filters, bulk editing, result states, and pagination. The
 * pane has its own status line for outcomes such as "Removed T-1 from Q3 ·
 * Undo".
 */
export function TicketListPane(props: Props) {
  return (
    <StatusLineRegion host={props.listRef}>
      <TicketListBody {...props} />
    </StatusLineRegion>
  );
}

function TicketListBody({
  workspace,
  bulk,
  listRef,
  planState,
  planBoardEmpty,
  onOpen,
  onCreate,
  filtersMenu: sharedFiltersMenu,
  planHeader,
  selectedOverride,
  navigator,
  hidden,
  visible = true,
  coldStartSkeleton = false,
  holdColdSkeleton = false,
  onColdStartSkeletonDone,
  projectNotice,
}: {
  workspace: TicketWorkspace;
  bulk: BulkEdit;
  listRef: RefObject<HTMLElement | null>;
  planState?: PlanViewState | undefined;
  /** Plan-scoped empty board state, supplied lazily by PlanWorkspaceShell. */
  planBoardEmpty?: ReactNode | undefined;
  onOpen: (reference: string, options?: RecordClickOptions) => void;
  onCreate: (
    trigger: HTMLButtonElement,
    status?: string,
    type?: string | null,
  ) => void;
  /** The Plan header's Filters menu, which the chip row shares. */
  filtersMenu?: FiltersMenuState;
  /** The Plan's header, when it sits over this pane beside an open ticket. */
  planHeader?: ReactNode;
  /** Active ticket tab highlight when a Plan shows tickets in its Tabs panel. */
  selectedOverride?: string | null;
  /** The List shares the window with the selected ticket. */
  navigator?: boolean;
  /** The Plan's Flow is shown in its place; the list stays mounted. */
  hidden?: boolean;
  /** False when covered by another view, expanded detail, or stacked narrow detail. */
  visible?: boolean;
  /** True when booted from a static Frame 1 skeleton shell before initial tickets settle. */
  coldStartSkeleton?: boolean;
  /** Keeps cold-start skeletons waiting while initial workspace-info classification settles. */
  holdColdSkeleton?: boolean;
  /** Clears the one-shot cold-start skeleton flag once initial load or navigation settles. */
  onColdStartSkeletonDone?: () => void;
  projectNotice?: ReactNode;
}) {
  const { ticketRows, planListDone } = usePreferences();
  const statusLine = useStatusLine();
  const {
    projects,
    plans,
    filter,
    query,
    setQuery,
    pages,
    resetPaging,
    showMore,
    matchingReferences,
    plan,
    status,
    tags,
    availability,
    family,
    source,
    setSource,
    sourceCounts,
    configuredSources,
    sourceRefresh,
    trash,
    tickets,
    counts,
    scopeTotal,
    total,
    grouped,
    selected,
    loading,
    refresh,
    scopeName,
    navigation,
    clearFilters,
    queryError,
    listFailure,
    refreshFailed,
  } = workspace;
  // Complete well counts are an independent, authoritative total while the
  // shared list read is unavailable; a failed well retains its own Retry.
  const boardTotal =
    workspace.layout === "board" &&
    workspace.board.columns.every((column) => column.total !== null)
      ? workspace.board.columns.reduce(
          (sum, column) => sum + (column.total ?? 0),
          0,
        )
      : null;
  const headerTotal = boardTotal ?? total;
  const boardEmpty =
    workspace.layout === "board" &&
    boardTotal === 0 &&
    workspace.board.columns.every(
      (column) =>
        !column.loading && !column.error && column.tickets.length === 0,
    );
  // A selection belongs to the view it was made in. Another scope, search,
  // filter or layout drops it, so the bar never acts on tickets that are no
  // longer listed; the board has no bar, so a selection never waits hidden
  // there (list B-08). Showing more keeps it.
  const viewKey = JSON.stringify([
    workspace.layout,
    workspace.groupedByType,
    filter,
    query,
    plan,
    status,
    tags,
    workspace.tagGroups,
    workspace.typeFilter,
    workspace.fieldChoices,
    availability,
    family,
    source,
    trash,
    navigation,
  ]);
  const listScopeKey = JSON.stringify([
    workspace.groupedByType,
    filter,
    plan,
    status,
    tags,
    workspace.tagGroups,
    workspace.typeFilter,
    workspace.fieldChoices,
    availability,
    family,
    source,
    query,
    trash,
  ]);
  // Wait for placeholders only once the current list has been replaced: kept
  // rows stay visible without filtering during the 300 ms grace period, then
  // placeholders take their place. An occluded cold start (document hidden
  // while listKnown === false) also keeps waiting rather than clearing into empty.
  const waiting =
    (loading ||
      holdColdSkeleton ||
      (coldStartSkeleton && workspace.listKnown === false)) &&
    !queryError;
  const initialViewKey = useRef(viewKey);
  useEffect(() => {
    if (coldStartSkeleton && (!waiting || viewKey !== initialViewKey.current)) {
      onColdStartSkeletonDone?.();
    }
  }, [coldStartSkeleton, waiting, viewKey, onColdStartSkeletonDone]);
  const listFailed = queryError || (refreshFailed && tickets.length === 0);
  const showRefreshFailure =
    refreshFailed &&
    !queryError &&
    (workspace.layout === "board" || tickets.length > 0);
  const listReadyForEmpty =
    !waiting && !listFailed && !refreshFailed && workspace.listKnown !== false;
  const {
    cascade,
    done: cascaded,
    showPlaceholders,
    continuousPlaceholders,
  } = useListCascade(workspace.layout, waiting, viewKey, {
    immediateInitial: coldStartSkeleton,
  });
  const [settledList, setSettledList] = useState({
    scopeKey: listScopeKey,
    grouped,
    groupedByType: workspace.groupedByType,
    counts,
    columns: workspace.columnSource,
    trash,
    project: navigation.project,
    plan: navigation.plan,
    readyView: navigation.kind === "ready",
    singleStatus: navigation.kind === "ready" || navigation.kind === "progress",
  });
  if (
    !waiting &&
    (settledList.scopeKey !== listScopeKey ||
      settledList.grouped !== grouped ||
      settledList.groupedByType !== workspace.groupedByType ||
      settledList.counts !== counts ||
      settledList.columns !== workspace.columnSource ||
      settledList.trash !== trash ||
      settledList.project !== navigation.project ||
      settledList.plan !== navigation.plan ||
      settledList.readyView !== (navigation.kind === "ready") ||
      settledList.singleStatus !==
        (navigation.kind === "ready" || navigation.kind === "progress"))
  ) {
    setSettledList({
      scopeKey: listScopeKey,
      grouped,
      groupedByType: workspace.groupedByType,
      counts,
      columns: workspace.columnSource,
      trash,
      project: navigation.project,
      plan: navigation.plan,
      readyView: navigation.kind === "ready",
      singleStatus:
        navigation.kind === "ready" || navigation.kind === "progress",
    });
  }
  const tabNavigator = navigator ? (selectedOverride ?? null) : null;
  // A Plan scope shows the Plan's own header instead of a plain title.
  const [markingDuplicate, setMarkingDuplicate] = useState(false);
  const [duplicateMounted, setDuplicateMounted] = useState(false);
  useEffect(() => {
    if (workspace.layout === "board") {
      void LazyTicketBoard.preload().catch(() => {});
    }
  }, [workspace.layout]);
  const lastRemoval = useRef(0);
  // The header's Filters menu and the chip row under it share one menu; in a
  // Plan scope the menu sits in the Plan header, which passes its state in.
  const ownFiltersMenu = useFiltersMenu();
  const filtersMenu = sharedFiltersMenu ?? ownFiltersMenu;
  const planScope = !trash && navigation.plan ? navigation.plan : "";
  const scopedPlan = plans.find((item) => item.id === planScope);
  // An archived Plan is read-only: no new tickets into it, no removing from it.
  const planWritable = scopedPlan !== undefined && !scopedPlan.archived;
  const removePlanTicket = useCallback(
    (ticket: BrowseTicket) => {
      if (!scopedPlan || !planState) return null;
      return (
        <IconButton
          disabled={planState.pending}
          label={`Remove ${ticket.reference} from ${scopedPlan.name}`}
          tooltipSide="top"
          onClick={() => {
            // A second click lands on the row that moved up:
            // ignore clicks for 400ms after a removal (P7).
            if (!allowRemoval(lastRemoval)) return;
            const { reference } = ticket;
            const { id, name } = scopedPlan;
            const runRemove = async () => {
              try {
                await planState.apply(() =>
                  plansClient.setMember(reference, null),
                );
                statusLine.show({
                  message: `Removed ${reference} from ${name}`,
                  undo: () =>
                    planState.apply(() => plansClient.setMember(reference, id)),
                });
              } catch (reason) {
                const failure = describeFailure(
                  reason,
                  `remove ${reference} from ${name}`,
                );
                statusLine.show({
                  tone: "error",
                  message: `${failure.title}. ${failure.sentence}`,
                  details: failure.details,
                  ...(failure.action === "retry" && {
                    action: {
                      label: "Retry",
                      run: () => void runRemove(),
                    },
                  }),
                });
              }
            };
            void runRemove();
          }}
        >
          <DesktopIcon name="X" size="inherit" />
        </IconButton>
      );
    },
    [scopedPlan, planState, statusLine],
  );
  const scopedProject =
    !trash && !scopedPlan
      ? projects.find((project) => project.id === navigation.project)
      : undefined;
  const archivedProject = scopedProject?.archived ? scopedProject : undefined;
  const workspaceFields = useWorkspaceFieldColumns();
  const cardFields =
    scopedProject && !archivedProject
      ? withWorkspaceFields(
          workspaceFields,
          scopedProject.fields,
          scopedProject.name,
          scopedProject.field_overrides,
        )
      : undefined;
  const addDisabled = scopedPlan?.archived === true || Boolean(archivedProject);
  const addType =
    workspace.typeFilter?.ids.length === 1 &&
    !workspace.typeFilter.include_empty
      ? workspace.typeFilter.ids[0]
      : undefined;
  const createInStatus = (trigger: HTMLButtonElement, status: string) =>
    addType ? onCreate(trigger, status, addType) : onCreate(trigger, status);
  const projectLifecycle = useProjectLifecycle(
    workspace.refreshCurrentScope,
    workspace.patchProject,
  );
  const focusFilter = useRef<{ id: string; owner: HTMLElement } | null>(null);
  const lastFocused = useRef<HTMLElement | null>(null);
  useLayoutEffect(() => {
    const list = listRef.current;
    const activation = focusFilter.current;
    const reactivated =
      activation &&
      projects.some(
        (project) => project.id === activation.id && !project.archived,
      );
    if (reactivated) focusFilter.current = null;
    if (!list || list.closest("[hidden]")) return;
    if (
      archivedProject &&
      lastFocused.current?.matches("[data-project-add]") &&
      !lastFocused.current.isConnected &&
      document.activeElement === document.body
    ) {
      list.focus();
    }
    if (reactivated && scopedProject?.id === activation.id) {
      if (
        document.activeElement !== activation.owner &&
        document.activeElement !== document.body
      )
        return;
      (
        list.querySelector<HTMLButtonElement>(
          "[data-ticket-filters-trigger]",
        ) ?? list
      ).focus();
    }
  }, [archivedProject, listRef, projects, scopedProject]);
  const filtered =
    navigation.plan !== plan ||
    status !== (navigation.kind === "progress" ? "In progress" : "") ||
    availability !== (navigation.kind === "ready" ? "Ready" : "") ||
    Boolean(query || tags || family || workspace.tagGroups.length) ||
    workspace.typeFilterActive ||
    (workspace.fieldChoices?.length ?? 0) > 0 ||
    source !== "all";
  const filterCount =
    [
      navigation.plan !== plan ? plan : "",
      navigation.kind !== "progress" ? status : "",
      navigation.kind !== "ready" ? availability : "",
      family,
      tags,
    ].filter(Boolean).length +
    workspace.tagGroups.length +
    Number(Boolean(workspace.typeFilter)) +
    (workspace.fieldChoices?.length ?? 0);
  // Empty unfiltered scopes share one rule; filtered empty scopes keep a way back.
  const bare =
    !loading &&
    !queryError &&
    !refreshFailed &&
    total === 0 &&
    tickets.length === 0 &&
    !filtered;
  const visibleTickets = useMemo(
    () =>
      waiting || filter === "all"
        ? tickets
        : tickets.filter((item) =>
            filter === "unlinked"
              ? item.project_id === null
              : item.project_id === filter,
          ),
    [waiting, filter, tickets],
  );
  const visibleTicketsRef = useRef(visibleTickets);
  useEffect(() => {
    visibleTicketsRef.current = visibleTickets;
  });
  const { bindView } = bulk;
  // "Show 50 more" (P17): the next rows arrive where the button was. For a
  // moment a click there is ignored, so a double click never opens a ticket
  // that slid under the pointer, and keyboard focus moves to the first new
  // row (list BD-09).
  const arriving = useRef<{ from: number; focused: boolean } | null>(null);
  const guardUntil = useRef(0);
  const shownCount = visibleTickets.length;
  useEffect(() => {
    const pending = arriving.current;
    if (!pending || shownCount <= pending.from) return;
    arriving.current = null;
    guardUntil.current = Date.now() + 400;
    const list = listRef.current;
    if (!pending.focused || !list) return;
    // A newly arrived Done ticket may be inside the folded group.
    for (const { reference } of visibleTicketsRef.current.slice(pending.from)) {
      const row = list.querySelector<HTMLElement>(
        `[data-ticket-reference="${reference}"]`,
      );
      if (row) {
        row.focus();
        return;
      }
    }
    list.focus();
  }, [shownCount, listRef]);
  useLayoutEffect(() => {
    bindView(viewKey);
  }, [viewKey, bindView]);
  const viewMatches = bulk.isCurrentView(viewKey);
  // Show bulk affordances (skip link, checked rows, floating bar) only when any
  // active bulk state belongs to this view, preventing a first-commit flash on switch.
  const showBulk =
    !trash &&
    viewMatches &&
    (bulk.selection.length > 0 || bulk.failure || bulk.notice || bulk.pending);
  const bulkVisited = useVisited(
    !trash &&
      workspace.layout === "list" &&
      viewMatches &&
      (bulk.selection.length > 0 ||
        Boolean(bulk.failure || bulk.notice || bulk.pending)),
  );
  const filterProps = {
    ...filterPropsOf(workspace),
    menu: filtersMenu,
  };
  const anchorReference = selected ?? selectedOverride;
  const allTickets = !trash && navigation.project === "all" && !navigation.plan;
  const globalQueue = allTickets && !filtered;
  const availabilityShortcuts = !trash &&
    (allTickets || navigation.kind === "all") &&
    !navigation.plan &&
    (!bare ||
      (allTickets &&
        (navigation.kind !== "all" ||
          Boolean(workspace.queueCounts?.total)))) && (
      <div
        role="group"
        aria-label="Availability"
        className="ticket-availability"
      >
        {(
          [
            {
              name: "Ready",
              icon: "CirclePlay",
              count: globalQueue
                ? (workspace.queueCounts?.ready ?? workspace.readyCount)
                : workspace.readyCount,
            },
            ...(allTickets
              ? ([
                  {
                    name: "In progress",
                    icon: "CircleDot",
                    count: globalQueue
                      ? workspace.queueCounts?.in_progress
                      : counts?.in_progress,
                  },
                ] as const)
              : []),
            {
              name: "Blocked",
              icon: "LockKeyhole",
              count: workspace.blockedCount,
            },
          ] as const
        ).map(({ name, icon, count }) => {
          const pressed =
            name === "In progress" ? status === name : availability === name;
          return (
            <Button
              key={name}
              variant={pressed ? "secondary" : "ghost"}
              size="compact"
              aria-label={
                count === undefined
                  ? `Filter by ${name}`
                  : `Filter by ${name}, ${count} ${noun(count, "ticket")}`
              }
              aria-pressed={pressed}
              onClick={() => {
                if (globalQueue && name !== "Blocked") {
                  workspace.scope(
                    pressed ? "all" : name === "Ready" ? "ready" : "progress",
                  );
                  if (pressed) workspace.setAvailability("");
                  return;
                }
                if (globalQueue && navigation.kind !== "all")
                  workspace.scope("all");
                if (name === "In progress")
                  workspace.setStatus(pressed ? "" : name);
                else workspace.setAvailability(pressed ? "" : name);
                resetPaging();
              }}
            >
              <DesktopIcon name={pressed ? "Check" : icon} />
              {name} {count !== undefined && <Count>{count}</Count>}
            </Button>
          );
        })}
      </div>
    );
  // What an empty list or board says (P9): one state for the whole view.
  const emptyView = trash ? (
    <EmptyState
      icon={<DesktopIcon name="Trash2" size="inherit" />}
      {...copyProps(emptyCopy("tickets-trash"))}
    />
  ) : filtered ? (
    <EmptyState
      icon={<DesktopIcon name="SearchX" size="inherit" />}
      role="status"
      {...copyProps(
        emptyCopy(
          query
            ? filterCount
              ? "tickets-search-filtered"
              : "tickets-search"
            : "tickets-filters",
          { query, name: scopeName, filters: filterCount },
        ),
      )}
      action={
        query || filterCount > 0 ? (
          <>
            {query && (
              <Button
                variant="outline"
                size="sm"
                onClick={() => {
                  setQuery("");
                  resetPaging();
                }}
              >
                Clear search
              </Button>
            )}
            {filterCount > 0 && (
              <Button
                variant="outline"
                size="sm"
                onClick={() => {
                  const pane = listRef.current;
                  (
                    pane?.querySelector<HTMLButtonElement>(
                      "[data-ticket-filters-trigger]",
                    ) ?? pane
                  )?.focus({ preventScroll: true });
                  clearFilters();
                }}
              >
                Clear filters
              </Button>
            )}
          </>
        ) : undefined
      }
    />
  ) : planScope ? (
    <EmptyState
      icon={<DesktopIcon name="Layers" size="inherit" />}
      {...copyProps(
        emptyCopy(addDisabled ? "plan-archived" : "plan-empty", {
          name: scopedPlan?.name ?? scopeName,
        }),
      )}
      action={
        addDisabled ? undefined : (
          <>
            <Button
              variant="outline"
              size="sm"
              onClick={() => planState?.setAdding(true)}
            >
              Add to Plan…
            </Button>
            <Button
              variant="outline"
              size="sm"
              onClick={(event) => onCreate(event.currentTarget)}
            >
              New ticket
            </Button>
          </>
        )
      }
    />
  ) : navigation.kind === "ready" ? (
    <EmptyState
      icon={<DesktopIcon name="Ticket" size="inherit" />}
      {...copyProps(emptyCopy("tickets-ready"))}
    />
  ) : navigation.kind === "progress" ? (
    <EmptyState
      icon={<DesktopIcon name="Ticket" size="inherit" />}
      {...copyProps(emptyCopy("tickets-progress"))}
    />
  ) : navigation.project === "unlinked" ? (
    <EmptyState
      icon={<DesktopIcon name="Ticket" size="inherit" />}
      {...copyProps(emptyCopy("tickets-no-project"))}
    />
  ) : navigation.project !== "all" ? (
    <EmptyState
      icon={<DesktopIcon name="Ticket" size="inherit" />}
      {...copyProps(
        emptyCopy(
          archivedProject ? "tickets-project-archived" : "tickets-project",
          { name: scopeName },
        ),
      )}
      action={
        !archivedProject && (
          <Button
            variant="outline"
            size="sm"
            data-project-add=""
            onClick={(event) => onCreate(event.currentTarget)}
          >
            New ticket
          </Button>
        )
      }
    />
  ) : (
    <EmptyState
      icon={<DesktopIcon name="Ticket" size="inherit" />}
      {...copyProps(emptyCopy("tickets-first-run"))}
      action={
        <Button
          size="sm"
          aria-keyshortcuts={ariaKeyShortcuts("new-ticket")}
          onClick={(event) => onCreate(event.currentTarget)}
        >
          New ticket
          <Kbd tone="inverted" aria-hidden="true">
            {shortcutLabel("new-ticket")}
          </Kbd>
        </Button>
      }
    />
  );
  return (
    <section
      className="ticket-list"
      data-view={workspace.layout}
      hidden={hidden}
      ref={listRef}
      tabIndex={-1}
      aria-labelledby="tickets-heading"
      onContextMenuCapture={() => {
        void LazyTicketContextMenuBody.preload({ speculative: true }).catch(
          () => {},
        );
      }}
      onKeyDownCapture={(event) => {
        if (
          event.key === "ContextMenu" ||
          (event.shiftKey && event.key === "F10")
        ) {
          void LazyTicketContextMenuBody.preload({ speculative: true }).catch(
            () => {},
          );
        }
      }}
      onFocusCapture={(event) => {
        lastFocused.current = event.target;
      }}
    >
      {/* A Plan's own header holds its controls: above both panes, or over this
          one when a ticket is open beside it. */}
      {planHeader}
      {!scopedPlan && (
        <PaneHeader
          title={allTickets ? "All tickets" : scopeName}
          titleId="tickets-heading"
          variant={availabilityShortcuts ? "responsive" : "default"}
          leadingActions={availabilityShortcuts}
          count={
            // First run (S20): the title alone over an empty workspace, and while
            // switching scopes the outgoing scope's count stays hidden.
            ((!waiting && workspace.listKnown) || boardTotal !== null) &&
            !bare && (
              // The noun sits outside Count so the number alone crossfades.
              <>
                <Count of={(filtered ? scopeTotal : null) ?? undefined}>
                  {headerTotal}
                </Count>
                {!(filtered && scopeTotal != null) && (
                  <span className="sr-only">
                    {" "}
                    {noun(headerTotal, "ticket")}
                  </span>
                )}
              </>
            )
          }
          actions={
            <>
              {archivedProject && (
                <PaneHeaderButton
                  variant="outline"
                  icon={<DesktopIcon name="ArchiveArrowUp" size="inherit" />}
                  label="Reactivate"
                  disabled={projectLifecycle.pending.has(archivedProject.id)}
                  onClick={(event) => {
                    const owner = event.currentTarget;
                    void projectLifecycle.change(archivedProject, false, {
                      beforeRefresh: () => {
                        focusFilter.current = { id: archivedProject.id, owner };
                      },
                    });
                  }}
                />
              )}
              {configuredSources.length > 0 && (
                <LazySourceRefresh
                  providers={configuredSources}
                  state={sourceRefresh}
                  tickets={tickets}
                />
              )}
              {!trash && (
                <BoardUnlocks
                  columns={
                    workspace.layout === "board"
                      ? workspace.board.columns
                      : undefined
                  }
                  tickets={workspace.layout === "list" ? tickets : undefined}
                  onOpen={onOpen}
                  unknown={
                    workspace.layout === "board"
                      ? workspace.board.columns.some(
                          (column) => column.total === null,
                        )
                      : waiting || listFailed || workspace.listKnown === false
                  }
                />
              )}
              {!trash && (!bare || scopedProject) && (
                <TicketFilters part="controls" {...filterProps} />
              )}
              {(!bare || archivedProject) && (
                <DisplayMenu
                  onError={workspace.setError}
                  project={scopedProject?.id}
                  fields={cardFields}
                  grouping={displayGrouping(workspace)}
                  onOpenChange={workspace.setTypeControlsOpen}
                  rowsOnly={trash || Boolean(navigation.plan)}
                  sorting={{
                    sort: workspace.sort,
                    missing: workspace.sortMissing,
                    fields: workspace.fields,
                    onSort: workspace.setSort,
                  }}
                />
              )}
            </>
          }
        >
          {archivedProject && <Badge size="sm">Archived</Badge>}
        </PaneHeader>
      )}
      {scopedPlan && availabilityShortcuts}
      {!trash && !scopedPlan && projectNotice}
      {!trash && <TicketFilters part="chips" {...filterProps} />}
      <TicketLayoutAnchor
        pane={listRef}
        layout={workspace.layout}
        visible={visible && !hidden}
        scope={listScopeKey}
        reference={anchorReference}
        title={
          tickets.find((ticket) => ticket.reference === anchorReference)?.title
        }
      />
      {
        <>
          {!trash && (configuredSources.length > 0 || source !== "all") && (
            <>
              <LazySourceFilter
                value={source}
                onChange={setSource}
                counts={sourceCounts}
                providers={configuredSources}
              />
            </>
          )}

          {showRefreshFailure && (
            <div role="status" className="refresh-failed">
              Can’t refresh. Showing the last{" "}
              {workspace.layout === "board" ? "board" : "list"}.{" "}
              <Button
                variant="link"
                size="sm"
                onClick={() =>
                  void (
                    workspace.retryList?.() ?? refresh({ reportFailure: true })
                  )
                }
              >
                Retry
              </Button>
              {workspace.listFailure && (
                <FailureDetails small details={workspace.listFailure.details} />
              )}
            </div>
          )}
          {/* Choosing Board: the rows fade out, then the columns fade up. The
              header and the Display menu stay put. */}
          <Presence mode="wait" initial={false}>
            {workspace.layout === "board" ? (
              <LazyTicketBoard
                key="board"
                workspace={workspace}
                visible={visible && !hidden}
                reveal={workspace.revealReady ? workspace.reveal : null}
                onRevealed={workspace.clearReveal}
                empty={
                  !boardEmpty
                    ? null
                    : scopedPlan && !filtered && planBoardEmpty
                      ? planBoardEmpty
                      : emptyView
                }
                onOpen={onOpen}
                {...(!addDisabled &&
                  !trash && {
                    onAdd: (status: string, trigger: HTMLButtonElement) =>
                      createInStatus(trigger, status),
                  })}
              />
            ) : (
              <ListScroller
                key="list"
                reveal={visible && !hidden ? workspace.reveal : null}
                onManualScroll={workspace.clearReveal}
                tabNavigator={tabNavigator}
                viewKey={viewKey}
                visible={visible}
                hidden={Boolean(hidden)}
                rememberScroll={workspace.rememberScroll}
                className="ticket-scroll"
                // The rows glide from where they were on screen, not from
                // where they sat before the list scrolled.
                layoutScroll
                exit={{
                  opacity: 0,
                  filter: `blur(${blur("out")}px)`,
                  transition: exitTransition(),
                }}
              >
                {listFailed ? (
                  <FailureState
                    failure={{
                      ...(listFailure ?? {
                        code: "failed",
                        title: "Couldn't load tickets",
                        sentence:
                          "Nothing was changed. Try again, or open Details to see why.",
                        action: "retry",
                        details: "",
                      }),
                      ...(trash && { title: "Couldn’t load Trash" }),
                    }}
                    onRetry={() =>
                      void (
                        workspace.retryList?.() ??
                        refresh({ reportFailure: true })
                      )
                    }
                  />
                ) : waiting && (showPlaceholders || tickets.length === 0) ? (
                  <WaitingGate when={showPlaceholders}>
                    <TicketRowsSkeleton
                      count={continuousPlaceholders ? 7 : 6}
                      continuous={continuousPlaceholders}
                      detailed={ticketRows === "detailed"}
                    />
                  </WaitingGate>
                ) : (
                  <>
                    {showBulk && bulk.selection.length > 0 && (
                      // The bar is last in the page but is the next thing to reach.
                      <a
                        className="skip-link"
                        href="#bulk-controls"
                        onClick={(event) => {
                          event.preventDefault();
                          document.getElementById("bulk-controls")?.focus();
                        }}
                      >
                        Skip to selection actions
                      </a>
                    )}
                    <TicketList
                      scopeKey={settledList.scopeKey}
                      cascade={cascade}
                      onCascaded={cascaded}
                      visible={visible && !hidden}
                      reveal={
                        workspace.revealReady && !waiting
                          ? workspace.reveal
                          : null
                      }
                      onRevealed={workspace.clearReveal}
                      tickets={visibleTickets}
                      hideSharedContext={Boolean(scopedPlan)}
                      empty={listReadyForEmpty ? emptyView : null}
                      scope={{
                        showPlan: !settledList.plan,
                        showProject: settledList.project === "all",
                        plans,
                        projects,
                      }}
                      selected={selected ?? selectedOverride ?? null}
                      {...(navigator !== undefined && { navigator })}
                      readyView={settledList.readyView}
                      trashView={settledList.trash}
                      sortedBy={workspace.sortedBy}
                      simple={ticketRows === "simple"}
                      // A status filter keeps its group header (board C); only the
                      // dedicated Ready and In progress views drop it.
                      singleStatus={settledList.singleStatus}
                      {...(settledList.groupedByType &&
                        settledList.counts?.ticket_types && {
                          typeGrouping: {
                            counts: settledList.counts.ticket_types,
                            ...(!addDisabled && {
                              onAdd: (
                                type: string | null,
                                trigger: HTMLButtonElement,
                              ) => onCreate(trigger, undefined, type),
                            }),
                          },
                        })}
                      {...(!settledList.groupedByType &&
                        settledList.grouped &&
                        settledList.counts && {
                          grouping: {
                            counts: settledList.counts,
                            source: settledList.columns,
                            // As the Board: a step of a named Workflow takes a
                            // new ticket only where its type is given.
                            noNewTickets: Boolean(
                              settledList.columns?.namedWorkflow && !addType,
                            ),
                            ...(scopedPlan && {
                              done: {
                                open: planListDone[scopedPlan.id] ?? false,
                                onOpenChange: (open: boolean) => {
                                  if (!setPlanListDone(scopedPlan.id, open))
                                    statusLine.show({
                                      tone: "error",
                                      message:
                                        "Could not remember the Done group for this Plan. Check local storage and try again.",
                                    });
                                },
                              },
                            }),
                            ...(!addDisabled && {
                              onAdd: (
                                status: string,
                                trigger: HTMLButtonElement,
                              ) => {
                                if (status === "Duplicate") {
                                  setDuplicateMounted(true);
                                  setMarkingDuplicate(true);
                                } else createInStatus(trigger, status);
                              },
                            }),
                          },
                        })}
                      selectable={!settledList.trash}
                      // Rows kept from the last view while this one loads
                      // belong to that view, so they cannot be selected.
                      selectionDisabled={
                        (bulk.pending && viewMatches) || waiting
                      }
                      bulkSelection={
                        viewMatches ? bulk.selection : EMPTY_SELECTION
                      }
                      onToggle={bulk.toggle}
                      onSelectMany={bulk.selectAll}
                      menu={{ projects, plans, bulk }}
                      onOpen={(reference, options) => {
                        if (Date.now() < guardUntil.current) return;
                        onOpen(reference, options);
                      }}
                      {...(scopedPlan &&
                        planWritable && {
                          rowAction: removePlanTicket,
                        })}
                    />
                  </>
                )}
                {!trash &&
                  !listFailed &&
                  !waiting &&
                  tickets.length > 0 &&
                  tickets.length < total && (
                    <Pager
                      more={Math.min(PAGE_SIZE, total - tickets.length)}
                      noun="tickets"
                      loading={
                        workspace.loadingMore ??
                        (loading && pages * PAGE_SIZE > tickets.length)
                      }
                      onMore={() => {
                        arriving.current = {
                          from: visibleTickets.length,
                          focused:
                            document.activeElement?.closest(
                              '[data-slot="pager"]',
                            ) != null,
                        };
                        showMore();
                      }}
                    />
                  )}
              </ListScroller>
            )}
          </Presence>
        </>
      }
      {duplicateMounted && (
        <LazyMarkDuplicateDialog
          open={markingDuplicate}
          onOpenChange={setMarkingDuplicate}
        />
      )}
      <ListOverlays>
        {/* Mounted from first bulk activity onward so exit animation and completion notices stay smooth. */}
        {!trash &&
          workspace.layout === "list" &&
          viewMatches &&
          bulkVisited && (
            <LazyBulkControls
              bulk={bulk}
              visible={visibleTickets}
              total={total}
              matchingReferences={matchingReferences}
              projects={projects}
              plans={plans}
            />
          )}
      </ListOverlays>
    </section>
  );
}

/** The rows' scroller, which ends a reveal once the person scrolls and keeps
    Plan ledger offsets across tab splits. It keeps its own element, so having
    one does not draw the rows a second time. */
function ListScroller({
  reveal,
  onManualScroll,
  tabNavigator,
  viewKey,
  visible,
  hidden,
  rememberScroll,
  ...props
}: Omit<ComponentProps<typeof m.div>, "onScroll"> & {
  reveal: TicketWorkspace["reveal"];
  onManualScroll: () => void;
  tabNavigator: string | null;
  viewKey: string;
  visible: boolean;
  hidden: boolean;
  rememberScroll: (scrollTop: number) => void;
}) {
  const [scroller, setScroller] = useState<HTMLDivElement | null>(null);
  const planListOffset = useRef<{ view: string; top: number | null } | null>(
    null,
  );
  useLayoutEffect(() => {
    if (!scroller || !visible || hidden) {
      planListOffset.current = null;
      return;
    }
    const offset = planListOffset.current;
    if (!tabNavigator) {
      planListOffset.current = null;
      if (offset?.view === viewKey && offset.top !== null) {
        scroller.scrollTo?.({ top: offset.top, behavior: "instant" });
        markProgrammaticScroll(scroller);
        rememberScroll(scroller.scrollTop);
      }
      return;
    }
    // Navigator rows are taller than ledger rows. Reveal the selected ticket
    // in the split and keep the ledger's offset for the way back.
    if (offset?.view !== viewKey)
      planListOffset.current = { view: viewKey, top: scroller.scrollTop };
    scroller
      .querySelector<HTMLElement>(`[data-ticket-reference="${tabNavigator}"]`)
      ?.scrollIntoView?.({ block: "nearest" });
    markProgrammaticScroll(scroller);
    return watchManualScroll(
      [scroller],
      () => {
        planListOffset.current = { view: viewKey, top: null };
      },
      { scrollKeys: ["PageUp", "PageDown"] },
    );
  }, [hidden, rememberScroll, scroller, tabNavigator, viewKey, visible]);
  useEffect(() => {
    if (!reveal || !scroller) return;
    return watchManualScroll([scroller], onManualScroll);
  }, [reveal, scroller, onManualScroll]);
  return (
    <m.div
      ref={setScroller}
      onScroll={(event) => {
        if (visible && !hidden && planListOffset.current?.top == null)
          rememberScroll(event.currentTarget.scrollTop);
      }}
      {...props}
    />
  );
}

/** Bulk actions float at the bottom; outcomes clear their reserved stack. */
function ListOverlays({ children }: { children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  const reserved = useRef(0);
  const [height, setHeight] = useState(0);
  const hidden = useContext(HiddenContext);
  useStatusLineInset(!hidden && height > 0 ? height + 8 : 0);
  useLayoutEffect(() => {
    const element = ref.current;
    // Every row inherits the reserve, so a hidden list keeps it until it is back.
    if (!element || hidden) return;
    const measure = () => {
      const next = element.getBoundingClientRect().height;
      setHeight(next);
      if (next === reserved.current) return;
      reserved.current = next;
      element
        .closest<HTMLElement>(".ticket-list")
        ?.style.setProperty("--list-overlays-height", `${next}px`);
    };
    measure();
    const observer =
      typeof ResizeObserver === "undefined"
        ? null
        : new ResizeObserver(measure);
    observer?.observe(element);
    return () => observer?.disconnect();
    // Measured once as it shows; the observer follows every later size change.
  }, [hidden]);
  return (
    <div className="ticket-list-overlays" ref={ref}>
      {children}
    </div>
  );
}

/** An empty state's title and sentence from the copy registry. */
function copyProps(copy: { title: string; sentence: string }) {
  return { title: copy.title, description: copy.sentence };
}

/** The props the Filters controls and chips share, from the workspace. */
function filterPropsOf(w: TicketWorkspace) {
  return {
    query: w.query,
    setQuery: w.setQuery,
    plan: w.plan,
    setPlan: w.setPlan,
    status: w.statusFilter,
    statusMissing: w.statusMissing,
    setStatus: w.setStatus,
    tags: w.tags,
    setTags: w.setTags,
    types: w.types,
    onOpenChange: w.setTypeControlsOpen,
    typeFilter: w.typeFilter,
    setTypeFilter: w.setTypeFilter,
    tagGroups: w.tagGroupSelections,
    setTagGroups: w.setTagGroups,
    fields: w.fields,
    fieldChoices: w.fieldChoices,
    setFieldChoices: w.setFieldChoices,
    fieldMissing: w.fieldMissing,
    agents: w.agents,
    tagVocabulary: w.tagVocabulary,
    availability: w.availability,
    setAvailability: w.setAvailability,
    family: w.family,
    setFamily: w.setFamily,
    plans: w.plans,
    resetPaging: w.resetPaging,
    navigation: w.navigation,
    clearFilters: w.clearFilters,
    scopeName: w.scopeName,
    total: w.total,
    scopeTotal: w.scopeTotal,
    counts: w.counts,
    columns: w.columnSource,
  };
}

function displayGrouping(
  workspace: TicketWorkspace,
): DisplayGroupingChoice | undefined {
  return workspace.canGroupByType
    ? {
        value: workspace.groupedByType ? "type" : "status",
        onChange: workspace.setGrouping,
      }
    : undefined;
}

/**
 * Filters and Display for a Plan's list and board, reached through the
 * Plan header's More menu instead of a second list header.
 */
export function PlanListControls({
  workspace,
  filtersMenu,
  onOpen,
}: {
  onOpen: (reference: string) => void;
  workspace: TicketWorkspace;
  /** Shared with the list's chip row, so a chip reopens this menu. */
  filtersMenu: FiltersMenuState;
}) {
  return (
    <>
      <TicketFilters
        part="controls"
        {...filterPropsOf(workspace)}
        menu={filtersMenu}
      />
      {workspace.layout === "board" && (
        <BoardUnlocks columns={workspace.board.columns} onOpen={onOpen} />
      )}
      <DisplayMenu
        onError={workspace.setError}
        rowsOnly
        grouping={displayGrouping(workspace)}
        onOpenChange={workspace.setTypeControlsOpen}
      />
    </>
  );
}
