import {
  memo,
  useDeferredValue,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  useContext,
  type KeyboardEvent,
  type ReactNode,
  type RefObject,
} from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import { FailureState } from "@/components/ui/failure-alert";
import { Input } from "@/components/ui/input";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { Skeleton } from "@/components/ui/skeleton";
import { StatusLineRegion } from "@/components/ui/status-line";
import { WaitingGate } from "@/components/ui/waiting";
import { PlanDiscussions } from "@/features/discussions/PlanDiscussions";
import { useReturnedDiscussion } from "@/features/discussions/return-to";
import { DocumentNavigation } from "@/features/documents/navigation";
import type { Project } from "@/lib/api/client";
import type { RecordClickOptions } from "@/features/tabs/record-tab-navigation";
import { plansClient, type Plan } from "@/lib/api/plans";
import { matchesShortcut } from "@/lib/shortcuts";
import { useWaitingDelay } from "@/lib/waiting";
import { useVisible, Visibility } from "@/lib/workspace-reads";
import { PlanRing } from "./PlanProgress";
import { PlanOverviewWrapUp } from "./PlanOverviewWrapUp";
import { PlanReviewCard } from "./review/PlanReviewCard";
import { PlanTicketsRail } from "./PlanTicketsRail";
import type { ReportPlanActivity } from "./plan-last-look";
import type { PlanOverviewWork } from "./plan-overview-work";
import { reportRecordShown } from "./plan-record-shown";
import { PlanRecordColumn } from "./record/PlanRecordColumn";
import { usePlanFeed, usePlanRecord } from "./record/use-plan-record";
import { usePlanAction, type PlanViewState } from "./usePlanView";
import "./plan-overview.css";
import "./plan-overview-split.css";

export type PlanOverviewPane = "plan" | "tickets";
type NarrowPane = PlanOverviewPane;

/**
 * The Plan Overview (Design v4 plan boards): one column under a `Plan |
 * Tickets` switch with Add tickets beside it. Tickets, grouped by status, is
 * what opens; Plan is the Plan's own record. Both stay mounted. Beside an open
 * ticket (`header` given) only the tickets stay, as the navigator.
 */
export const PlanOverview = memo(function PlanOverview({
  plan,
  plans,
  state,
  work,
  projects,
  selected,
  onOpen,
  paneRef,
  activityVisible,
  onActivitySeen,
  header,
  narrow = false,
  initialPane,
  onPaneChange,
  onScroll,
}: {
  plan: Plan;
  plans: readonly Plan[];
  state: PlanViewState;
  work: PlanOverviewWork | null;
  projects: readonly Project[];
  selected: string | null;
  onOpen: (
    reference: string,
    trigger?: HTMLElement,
    options?: RecordClickOptions,
  ) => void;
  paneRef: RefObject<HTMLElement | null>;
  activityVisible: boolean;
  onActivitySeen: ReportPlanActivity;
  /** The Plan's compact header, when a ticket is open beside this pane. */
  header?: ReactNode;
  /**
   * Shown in a Tabs panel tab (Design v4 `inTab`): the Plan record is chosen
   * first and the switch carries the "3 of 8 done" summary, not Add tickets.
   */
  narrow?: boolean;
  /** Remembered side for this Plan when returning to it. */
  initialPane?: PlanOverviewPane | undefined;
  /** Reports when the person switches between the Plan and Tickets sides. */
  onPaneChange?: ((pane: PlanOverviewPane) => void) | undefined;
  /** How far the Overview is scrolled, as it changes. */
  onScroll?: (top: number) => void;
}) {
  const { view, loadError, reload } = state;
  const waitingPlan = useWaitingDelay(!view && !loadError, plan.id);
  const titleId = useId();
  const beside = Boolean(header);
  const layout = beside ? "navigator" : "single";
  const [pane, setPaneState] = useState<NarrowPane>(
    initialPane ?? (narrow ? "plan" : "tickets"),
  );
  const setPane = (next: NarrowPane) => {
    setPaneState(next);
    onPaneChange?.(next);
  };
  // Coming back from an Agent's Chat lands on the pane that holds the comments.
  const back = useReturnedDiscussion(plan.id);
  if (back && pane !== "plan") setPaneState("plan");
  const shown = useVisible() && activityVisible;
  const planShown = !beside && pane === "plan";
  const ticketsShown = beside || pane === "tickets";
  useLayoutEffect(
    () => (planShown ? reportRecordShown(plan.id) : undefined),
    [plan.id, planShown],
  );
  // Start the record and Activity feed in the same tick as the Plan view so
  // the column has no multi-round waterfall while `show_plan` settles.
  const { record: preloadedRecord } = usePlanRecord(plan.id, !beside);
  const unread = preloadedRecord?.unread ?? false;
  const feedNeeded =
    !beside &&
    !(
      preloadedRecord !== null &&
      preloadedRecord.update_count === 0 &&
      preloadedRecord.event_count === 0
    );
  // The scroller that is remembered: the record column, or the navigator beside a ticket.
  const scrollRef = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const scroll = scrollRef.current;
    if (!scroll || typeof ResizeObserver === "undefined") return;
    const update = () => {
      const width = `${scroll.offsetWidth - scroll.clientWidth}px`;
      if (scroll.style.getPropertyValue("--plan-overview-scrollbar") !== width)
        scroll.style.setProperty("--plan-overview-scrollbar", width);
    };
    update();
    const observer = new ResizeObserver(update);
    observer.observe(scroll);
    return () => observer.disconnect();
  }, [beside]);
  const current = view?.plan.id === plan.id ? view.plan : plan;
  const openDocument = useContext(DocumentNavigation);
  const spec =
    view?.plan.id === plan.id
      ? (view.documents.find((doc) => doc.id === view.plan.spec_document_id) ??
        null)
      : null;
  const discussions = (
    // Comments out of view read nothing as seen.
    <Visibility hidden={!activityVisible || !planShown}>
      <PlanDiscussions
        key={plan.id}
        planId={plan.id}
        name={current.name}
        spec={spec}
        readOnly={current.archived}
        onOpenTicket={onOpen}
        onOpenSpec={() => {
          if (spec) openDocument?.(spec.id, `Back to ${current.name}`);
        }}
      />
    </Visibility>
  );
  // The title leads both panes; only the first carries the page's heading id.
  const doneCount = view?.counts.done ?? 0;
  const totalCount = view
    ? view.counts.done +
      view.counts.todo +
      view.counts.in_review +
      view.counts.in_progress
    : 0;
  const head = (id?: string) => (
    <header className="plan-overview-head">
      <h1
        {...(id && { id })}
        className="ui-section-title plan-overview-title"
        data-archived={current.archived || undefined}
        tabIndex={-1}
      >
        {current.name}
      </h1>
      <PlanPurpose key={plan.id} plan={current} state={state} />
    </header>
  );
  // The report and your answer lead; archiving follows them.
  const wrapUp =
    view && view.members.length > 0 ? (
      <>
        <PlanReviewCard
          planId={view.plan.id}
          first={view.review}
          members={view.members}
          spec={spec}
          onOpen={onOpen}
          onEvidence={() => setPane("plan")}
        />
        <PlanOverviewWrapUp view={view} plans={plans} state={state} />
      </>
    ) : null;
  // Design v4: the switch scrolls with the page, so each pane carries one.
  const switchRow = (
    <div className="plan-overview-switch">
      <SegmentedControl<NarrowPane>
        aria-label="Overview section"
        variant="section"
        value={pane}
        onValueChange={setPane}
        options={[
          {
            value: "plan",
            label: "Plan",
            ...(unread && { unread: "new update" }),
          },
          {
            value: "tickets",
            label: "Tickets",
          },
        ]}
      />
      {/* A full page without Details still says how far the Plan is. */}
      {!narrow && view && totalCount > 0 && (
        <span className="plan-overview-switch-progress">
          <PlanRing name={current.name} counts={view.counts} decorative />
          {doneCount} of {totalCount} done
        </span>
      )}
      {narrow && view ? (
        <span className="plan-overview-switch-summary">
          {doneCount} of {totalCount} done
        </span>
      ) : (
        // An empty Plan's empty state already offers Add tickets.
        !current.archived &&
        !(view && view.members.length === 0) && (
          <Button
            variant="outline"
            size="compact"
            disabled={state.pending}
            onClick={() => state.setAdding(true)}
          >
            <DesktopIcon name="Plus" size={14} />
            Add tickets
          </Button>
        )
      )}
    </div>
  );
  const remember = (event: { currentTarget: HTMLElement }) =>
    onScroll?.(event.currentTarget.scrollTop);
  return (
    <section
      className="plan-overview"
      data-layout={layout}
      data-compact={narrow || undefined}
      {...(beside
        ? { "aria-label": current.name }
        : { "aria-labelledby": titleId })}
      onKeyDown={moveBetweenPlanOverviewRows}
      ref={paneRef}
    >
      {header}
      <PreloadPlanFeed planId={plan.id} active={feedNeeded} />
      <StatusLineRegion host={paneRef}>
        <div className="plan-overview-split" data-layout={layout}>
          {!beside && (
            <div
              className={
                planShown
                  ? "plan-overview-record plan-overview-scroll"
                  : "plan-overview-record"
              }
              ref={scrollRef}
              hidden={!planShown}
              onScroll={remember}
            >
              <div className="plan-overview-column">
                {switchRow}
                <DeferredSlot
                  ready={Boolean(view)}
                  immediate={planShown}
                  fallback={
                    <>
                      {planShown ? head(titleId) : null}
                      {!planShown ? null : loadError ? (
                        <FailureState failure={loadError} onRetry={reload} />
                      ) : (
                        <WaitingGate when={waitingPlan}>
                          <div
                            className="plan-overview-loading"
                            role="status"
                            aria-label="Loading Plan"
                          >
                            <Skeleton className="h-4 w-3/4" />
                            <Skeleton className="h-4 w-1/2" />
                          </div>
                        </WaitingGate>
                      )}
                    </>
                  }
                >
                  {() =>
                    view ? (
                      <PlanRecordColumn
                        view={view}
                        state={state}
                        head={
                          planShown ? (
                            <>
                              {head(titleId)}
                              {discussions}
                            </>
                          ) : null
                        }
                        wrapUp={planShown && !ticketsShown ? wrapUp : null}
                        start={planShown && !ticketsShown}
                        visible={shown && planShown}
                        shortcutsActive={
                          shown && planShown && selected === null
                        }
                      />
                    ) : null
                  }
                </DeferredSlot>
              </div>
            </div>
          )}
          <aside
            className="plan-overview-rail"
            hidden={!ticketsShown}
            aria-label="Plan tickets"
          >
            <div
              // The scroller whose position is remembered is the one on show.
              className={
                beside || !planShown
                  ? "plan-overview-rail-scroll plan-overview-scroll"
                  : "plan-overview-rail-scroll"
              }
              ref={beside ? scrollRef : undefined}
              onScroll={beside || !planShown ? remember : undefined}
            >
              <div className="plan-overview-rail-column">
                {!beside && switchRow}
                <DeferredSlot ready={Boolean(view)} immediate={ticketsShown}>
                  {() => (
                    <PlanTicketsRail
                      plan={plan}
                      state={state}
                      work={work}
                      projects={projects}
                      plans={plans}
                      selected={selected}
                      onOpen={onOpen}
                      activityVisible={shown && ticketsShown}
                      onActivitySeen={onActivitySeen}
                      failureHere={beside || !planShown}
                      head={beside || planShown ? null : head(titleId)}
                      page={!beside}
                      lead={ticketsShown ? wrapUp : null}
                    />
                  )}
                </DeferredSlot>
              </div>
            </div>
          </aside>
        </div>
      </StatusLineRegion>
    </section>
  );
});

/**
 * Isolates `useDeferredValue` inside the hidden side's slot so mounting that
 * side after the first frame does not re-render `PlanOverview` or the visible side.
 */
function DeferredSlot({
  ready,
  immediate,
  children,
  fallback = null,
}: {
  ready: boolean;
  immediate: boolean;
  children: () => ReactNode;
  fallback?: ReactNode;
}) {
  const deferred = useDeferredValue(ready, immediate);
  return deferred || immediate ? children() : fallback;
}

function PreloadPlanFeed({
  planId,
  active,
}: {
  planId: string;
  active: boolean;
}) {
  usePlanFeed(planId, false, active);
  return null;
}

function moveBetweenPlanOverviewRows(event: KeyboardEvent<HTMLElement>) {
  const key = event.key.toLowerCase();
  const target = event.target;
  if (
    (key !== "j" && key !== "k") ||
    !matchesShortcut(event, "list-move") ||
    event.defaultPrevented ||
    event.nativeEvent.isComposing ||
    !(target instanceof HTMLElement) ||
    target.isContentEditable ||
    target.closest(
      "input, textarea, select, [role=combobox], [role=menu], [role=dialog]",
    )
  )
    return;
  const rows = [
    ...event.currentTarget.querySelectorAll<HTMLButtonElement>(
      ".plan-overview-row-open",
    ),
  ].filter((row) => !row.closest("[inert]"));
  const from = rows.findIndex((row) => row.closest("li")?.contains(target));
  const index =
    from === -1
      ? key === "j"
        ? 0
        : rows.length - 1
      : from + (key === "j" ? 1 : -1);
  const next = rows[index];
  if (!next) return;
  event.preventDefault();
  next.focus();
}

function PlanPurpose({ plan, state }: { plan: Plan; state: PlanViewState }) {
  const act = usePlanAction(state);
  const [draft, setDraft] = useState<string | null>(null);
  const button = useRef<HTMLButtonElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const saving = useRef(false);
  const { purpose } = plan;
  const purposeId = useId();
  function close(source: "blur" | "keyboard") {
    const restoreFocus =
      source === "keyboard" && field.current === document.activeElement;
    setDraft(null);
    if (restoreFocus)
      window.setTimeout(() => {
        if (document.activeElement === document.body) button.current?.focus();
      });
  }
  async function commit(source: "blur" | "keyboard") {
    if (draft === null || saving.current) return;
    if (draft.trim() === purpose.trim()) return close(source);
    const editor = field.current;
    saving.current = true;
    const saved = await act(
      () => plansClient.setPurpose(plan.id, draft.trim()),
      "save the purpose",
    );
    saving.current = false;
    if (saved && field.current === editor) close(source);
  }
  if (draft !== null)
    return (
      <div className="plan-overview-purpose">
        <Input
          ref={field}
          variant="inline"
          aria-label="Purpose"
          placeholder="e.g. Make the board feel stable and fast"
          autoFocus
          value={draft}
          readOnly={state.pending}
          onChange={(event) => setDraft(event.target.value)}
          onBlur={() => void commit("blur")}
          onKeyDown={(event) => {
            if (event.key === "Enter") {
              event.preventDefault();
              void commit("keyboard");
            } else if (event.key === "Escape") {
              event.stopPropagation();
              close("keyboard");
            }
          }}
        />
      </div>
    );
  if (plan.archived && !purpose) return null;
  return (
    <div className="plan-overview-purpose">
      {plan.archived ? (
        <p id={purposeId} className="plan-overview-purpose-text">
          {purpose}
        </p>
      ) : (
        <button
          ref={button}
          type="button"
          className="plan-overview-purpose-edit"
          aria-label={purpose ? `Edit purpose: ${purpose}` : "Add purpose"}
          onClick={() => setDraft(purpose)}
        >
          <span id={purposeId} className="plan-overview-purpose-text">
            {purpose || "Add purpose"}
          </span>
          <DesktopIcon name="Pencil" size="inherit" />
        </button>
      )}
    </div>
  );
}
