import {
  useContext,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
  type RefObject,
} from "react";
import { FileText, GitPullRequest, Pencil } from "lucide-react";
import { Button } from "@/components/ui/button";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import { Input } from "@/components/ui/input";
import { RecordLink } from "@/components/ui/record-link";
import { ExternalLinkMenu } from "@/components/ui/record-link-menu";
import { Skeleton } from "@/components/ui/skeleton";
import { StatusLineRegion } from "@/components/ui/status-line";
import { Tooltip } from "@/components/ui/tooltip";
import { useStatusLine } from "@/components/ui/use-status-line";
import { DocumentNavigation } from "@/features/documents/navigation";
import type { Project } from "@/lib/api/client";
import { plansClient, type Plan, type View } from "@/lib/api/plans";
import { compactAgo, formatDateTime } from "@/lib/format";
import { matchesShortcut } from "@/lib/shortcuts";
import { useNow } from "@/lib/use-now";
import { Visibility } from "@/lib/workspace-reads";
import { PlanDocumentContextMenu, PlanDocuments } from "./PlanDocuments";
import { PlanEmptyState } from "./PlanEmptyState";
import { PlanOverviewChanges } from "./PlanOverviewChanges";
import { PlanOverviewFiles } from "./PlanOverviewFiles";
import { PlanOverviewSections } from "./PlanOverviewSections";
import { PlanOverviewStrip } from "./PlanOverviewStrip";
import { PlanOverviewWrapUp } from "./PlanOverviewWrapUp";
import type { ReportPlanActivity } from "./plan-last-look";
import type { PlanOverviewWork } from "./plan-overview-work";
import { usePlanOverviewFiles } from "./usePlanOverviewFiles";
import { usePlanAction, type PlanViewState } from "./usePlanView";
import "./plan-overview.css";

export function PlanOverview({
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
  onScroll,
}: {
  plan: Plan;
  plans: readonly Plan[];
  state: PlanViewState;
  work: PlanOverviewWork | null;
  projects: readonly Project[];
  selected: string | null;
  onOpen: (reference: string, trigger?: HTMLElement) => void;
  paneRef: RefObject<HTMLElement | null>;
  activityVisible: boolean;
  onActivitySeen: ReportPlanActivity;
  /** The Plan's compact header, when a ticket is open beside this pane. */
  header?: ReactNode;
  /** How far the Overview is scrolled, as it changes. */
  onScroll?: (top: number) => void;
}) {
  const { view, loadError, reload } = state;
  const titleId = useId();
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
  }, []);
  const openDocument = useContext(DocumentNavigation);
  const current = view?.plan.id === plan.id ? view.plan : plan;
  const files = usePlanOverviewFiles(
    view?.members.length ? plan.id : null,
    work,
  );
  const spec = view?.documents.find(
    (document) => document.id === view.plan.spec_document_id,
  );
  return (
    <section
      className="plan-overview"
      aria-labelledby={titleId}
      onKeyDown={moveBetweenPlanOverviewRows}
      ref={paneRef}
    >
      {header}
      <StatusLineRegion host={paneRef}>
        <div
          className="plan-overview-scroll"
          ref={scrollRef}
          onScroll={(event) => onScroll?.(event.currentTarget.scrollTop)}
        >
          <div className="plan-overview-column">
            <header className="plan-overview-head">
              <h1
                id={titleId}
                className="ui-section-title plan-overview-title"
                tabIndex={-1}
              >
                {current.name}
              </h1>
              <PlanPurpose key={plan.id} plan={current} state={state} />
              {(spec || view?.pull_request) && (
                <div className="plan-overview-links">
                  {spec && view && (
                    <PlanDocumentContextMenu
                      doc={spec}
                      view={view}
                      state={state}
                    >
                      <RecordLink
                        variant="row"
                        onClick={() =>
                          openDocument?.(spec.id, `Back to ${current.name}`)
                        }
                        aria-label={`Spec: ${spec.heading}`}
                      >
                        <FileText aria-hidden="true" />
                        {spec.heading}
                      </RecordLink>
                    </PlanDocumentContextMenu>
                  )}
                  {view?.pull_request && (
                    <PlanPullRequestLink
                      planId={current.id}
                      url={view.pull_request}
                    />
                  )}
                </div>
              )}
            </header>
            {view && work ? (
              <>
                {loadError && (
                  <FailureAlert
                    failure={loadError}
                    onRetry={reload}
                    size="compact"
                  />
                )}
                {view.members.length > 0 ? (
                  <>
                    <div className="plan-overview-progress">
                      <PlanOverviewProgress view={view} work={work} />
                      <PlanOverviewStrip
                        strip={work.strip}
                        selected={selected}
                        onOpen={onOpen}
                      />
                    </div>
                    <PlanOverviewWrapUp
                      view={view}
                      plans={plans}
                      state={state}
                    />
                    <PlanOverviewSections
                      planId={current.id}
                      plans={plans}
                      work={work}
                      updates={view.latest_updates}
                      statusSince={view.status_since}
                      projects={projects}
                      selected={selected}
                      onOpen={onOpen}
                      files={files.byTicket}
                      onOpenFiles={files.openGroup}
                    />
                    <PlanOverviewFiles
                      archived={current.archived}
                      state={files}
                      onOpenTicket={onOpen}
                    />
                  </>
                ) : (
                  <PlanEmptyState
                    variant="overview"
                    view={view}
                    onAdd={() => state.setAdding(true)}
                  />
                )}
                <Visibility hidden={!activityVisible}>
                  <PlanOverviewChanges
                    plan={current}
                    members={view.members}
                    projects={projects}
                    plans={plans}
                    selected={selected}
                    onOpen={onOpen}
                    onSeen={onActivitySeen}
                  />
                </Visibility>
                <PlanDocuments view={view} state={state} />
              </>
            ) : loadError ? (
              <FailureState failure={loadError} onRetry={reload} />
            ) : (
              <div
                className="plan-overview-loading"
                role="status"
                aria-label="Loading Plan"
              >
                <Skeleton className="h-6 w-32" />
                <div className="plan-overview-strip" aria-hidden="true">
                  <div className="plan-overview-strip-track">
                    <Skeleton className="h-full w-full" />
                  </div>
                </div>
                <div className="plan-overview-loading-rows" aria-hidden="true">
                  {[1, 2, 3].map((row) => (
                    <div className="plan-overview-loading-row" key={row}>
                      <Skeleton className="h-4" />
                      <Skeleton className="h-4" />
                      <Skeleton className="h-4" />
                    </div>
                  ))}
                </div>
              </div>
            )}
          </div>
        </div>
      </StatusLineRegion>
    </section>
  );
}

function PlanPullRequestLink({ planId, url }: { planId: string; url: string }) {
  const statusLine = useStatusLine();
  let number: string | undefined;
  try {
    number = new URL(url).pathname.match(/\/(\d+)\/?$/)?.[1];
  } catch {
    return null;
  }
  const open = () => {
    void plansClient.openPullRequest(planId, url).catch(() => {
      statusLine.show({
        tone: "error",
        message: "Couldn’t open the pull request.",
      });
    });
  };
  return (
    <ExternalLinkMenu href={url} onOpen={open}>
      <RecordLink
        variant="row"
        aria-label={number ? `Pull request #${number}` : "Pull request"}
        onClick={open}
      >
        <GitPullRequest aria-hidden="true" />
        {number ? `#${number}` : "Pull request"}
      </RecordLink>
    </ExternalLinkMenu>
  );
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

function PlanOverviewProgress({
  view,
  work,
}: {
  view: View;
  work: PlanOverviewWork;
}) {
  const { counts } = view;
  const now = useNow();
  const words = [
    { count: counts.in_review, label: "in review", status: "review" },
    { count: counts.in_progress, label: "in progress", status: "progress" },
    { count: work.sections.ready.length, label: "ready", status: "ready" },
    {
      count: work.sections.blocked.length,
      label: "blocked",
      status: "blocked",
    },
    {
      count: work.sections.held.length,
      label: "held by source",
      status: "held",
    },
  ];
  let newest: { timestamp: string; epoch: number } | undefined;
  for (const member of view.members) {
    for (const timestamp of [
      member.updated_at,
      member.latest_update?.reported_at,
    ]) {
      if (!timestamp) continue;
      const epoch = Date.parse(timestamp);
      if (Number.isFinite(epoch) && (!newest || epoch > newest.epoch))
        newest = { timestamp, epoch };
    }
  }
  const age = newest && compactAgo(newest.timestamp, now);
  const moved =
    age === "now"
      ? "just now"
      : age && /^\d+[mhd]$/.test(age)
        ? `${age} ago`
        : age;
  return (
    <div className="plan-overview-progress-line">
      <span className="plan-overview-progress-count">
        {counts.done} of{" "}
        {counts.done + counts.todo + counts.in_review + counts.in_progress} done
      </span>
      {words.map(
        ({ count, label, status }) =>
          count > 0 && (
            <span className="plan-overview-progress-word" key={status}>
              <span
                className="plan-overview-swatch"
                data-status={status}
                aria-hidden="true"
              />
              {count} {label}
            </span>
          ),
      )}
      {newest && moved && (
        <Tooltip content={formatDateTime(newest.timestamp)}>
          <time dateTime={newest.timestamp} tabIndex={0}>
            {moved}
          </time>
        </Tooltip>
      )}
    </div>
  );
}

function PlanPurpose({ plan, state }: { plan: Plan; state: PlanViewState }) {
  const act = usePlanAction(state);
  const [draft, setDraft] = useState<string | null>(null);
  const [expanded, setExpanded] = useState(false);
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
        <p
          id={purposeId}
          className="plan-overview-purpose-text"
          data-expanded={expanded}
        >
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
          <span
            id={purposeId}
            className="plan-overview-purpose-text"
            data-expanded={expanded}
          >
            {purpose || "Add purpose"}
          </span>
          <Pencil aria-hidden="true" />
        </button>
      )}
      {purpose.length > 150 && (
        <Button
          variant="ghost"
          size="xs"
          aria-controls={purposeId}
          aria-expanded={expanded}
          onClick={() => setExpanded(!expanded)}
        >
          {expanded ? "Show less" : "Show more"}
        </Button>
      )}
    </div>
  );
}
