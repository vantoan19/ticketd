import {
  Fragment,
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
  type ComponentProps,
} from "react";
import { ArchiveRestore, Layers } from "@/lib/icons";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import { enter } from "@/components/ui/enter";
import { Count } from "@/components/ui/count";
import { EmptyState } from "@/components/ui/empty-state";
import { ManagementPage, PageHeader } from "@/components/ui/page-header";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { useStatusLine } from "@/components/ui/use-status-line";
import {
  useGroupedListFocus,
  type GroupedListItemProps,
} from "@/components/ui/use-grouped-list";
import { useOwnerEndingGuard } from "@/features/tabs/owner-ending";
import { WaitingGate } from "@/components/ui/waiting";
import { describeFailure } from "@/lib/api/describe-failure";
import { plansClient, type Plan } from "@/lib/api/plans";
import { emptyCopy } from "@/lib/empty-copy-views";
import { matchesShortcut, shortcutLabel } from "@/lib/shortcuts";
import { useWaitingDelay } from "@/lib/waiting";
import { Tooltip } from "@/components/ui/tooltip";
import { NewPlanDialog } from "./NewPlanDialog";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import type { FailureDescription } from "@/lib/api/describe-failure";
import { PlanRowMenu } from "./PlanRowMenu";
import { PlanIndexRow, PlanIndexRowSkeleton } from "./PlanIndexRow";
import {
  usePlanAgents,
  usePlanIndexData,
  type PlanIndexData,
} from "./plan-index-data";
import "./plan-index.css";
/**
 * The Plans page (DESIGN.md section 10): a management page with "New Plan"
 * in its header, Active and Archived as one segmented choice, and one card per
 * Plan with its progress. An archived Plan reactivates with Undo.
 */
export function PlanList({
  plans,
  known = true,
  failure = null,
  retry,
  archived,
  onOpen,
  onArchivedChange,
  refresh,
}: {
  plans: Plan[];
  known?: boolean;
  failure?: FailureDescription | null;
  retry?: () => Promise<void>;
  archived: boolean;
  onOpen: (id: string) => void;
  /** Switches between the Active and Archived Plans. */
  onArchivedChange?: (archived: boolean) => void;
  refresh: () => Promise<void>;
}) {
  const [creating, setCreating] = useState(false);
  const [pending, setPending] = useState("");
  const statusLine = useStatusLine();
  const ownerEnding = useOwnerEndingGuard();
  const shown = useMemo(
    () => plans.filter((item) => item.archived === archived),
    [plans, archived],
  );
  const empty = emptyCopy(archived ? "plans-archived" : "plans");

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (
        event.defaultPrevented ||
        event.isComposing ||
        event.repeat ||
        document.querySelector(
          '[role="dialog"], [role="menu"], [role="listbox"]',
        ) ||
        (event.target instanceof Element &&
          event.target.closest(
            "input, textarea, select, [contenteditable=true]",
          ))
      )
        return;
      if (matchesShortcut(event, "new-plan")) {
        event.preventDefault();
        setCreating(true);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  async function reactivate(item: Plan) {
    setPending(item.id);
    try {
      await plansClient.change(item.id, null, false);
      await refresh();
      statusLine.show({
        message: `Reactivated ${item.name}`,
        undo: async () => {
          await ownerEnding.guard(
            {
              owner: { kind: "plan", id: item.id },
              name: item.name,
              action: "archive",
            },
            async () => {
              await plansClient.change(item.id, null, true);
              await refresh();
            },
          );
        },
      });
    } catch (reason) {
      const failure = describeFailure(reason, `reactivate ${item.name}`);
      statusLine.show({
        tone: "error",
        message: `${failure.title}. ${failure.sentence}`,
        details: failure.details,
        ...(failure.action === "retry" && {
          action: { label: "Retry", run: () => reactivate(item) },
        }),
      });
    } finally {
      setPending("");
    }
  }

  return (
    <ManagementPage
      layout="centered"
      ownEntrance
      aria-labelledby="plan-index-heading"
    >
      <div {...enter(0)}>
        <PageHeader
          title="Plans"
          titleId="plan-index-heading"
          {...(shown.length > 0 && { count: <Count>{shown.length}</Count> })}
          actions={
            <>
              {onArchivedChange && (
                <SegmentedControl
                  aria-label="Which Plans"
                  value={archived ? "archived" : "active"}
                  onValueChange={(value) =>
                    onArchivedChange(value === "archived")
                  }
                  options={[
                    { value: "active", label: "Active" },
                    { value: "archived", label: "Archived" },
                  ]}
                />
              )}
              <Tooltip content="New Plan" shortcut={shortcutLabel("new-plan")}>
                <Button size="sm" onClick={() => setCreating(true)}>
                  <DesktopIcon name="Plus" size={14} data-icon="inline-start" />{" "}
                  New Plan
                </Button>
              </Tooltip>
            </>
          }
        />
      </div>
      {known && failure && (
        <FailureAlert
          failure={failure}
          onRetry={retry ?? refresh}
          size="compact"
        />
      )}
      {!known ? (
        failure ? (
          <FailureState failure={failure} onRetry={retry ?? refresh} />
        ) : (
          <LoadingPlans count={2} />
        )
      ) : shown.length === 0 ? (
        // "New Plan" sits in the header beside it: no second action (P9).
        <EmptyState
          icon={<Layers />}
          title={empty.title}
          description={empty.sentence}
        />
      ) : (
        <PlanIndexRows
          key={archived ? "archived" : "active"}
          plans={shown}
          archived={archived}
          onOpen={onOpen}
          pending={pending}
          reactivate={reactivate}
        />
      )}
      <NewPlanDialog
        open={creating}
        onOpenChange={setCreating}
        refresh={refresh}
        onCreated={onOpen}
      />
      {ownerEnding.dialog}
    </ManagementPage>
  );
}

function LoadingPlans({ count }: { count: number }) {
  const waiting = useWaitingDelay(true);
  return (
    <WaitingGate when={waiting}>
      <div role="status" aria-label="Loading Plans">
        <span className="sr-only">Loading Plans…</span>
        <ul className="plan-index-list" aria-hidden="true">
          {Array.from({ length: count }, (_, index) => (
            <li key={index}>
              <PlanIndexRowSkeleton />
            </li>
          ))}
        </ul>
      </div>
    </WaitingGate>
  );
}

const GROUP_ABOVE = 9;
const GROUP_NAMES = [
  "Waiting for you",
  "In progress",
  "Not started",
  "All done",
];

function planGroup(counts: PlanIndexData["counts"]) {
  if (!counts) return 2;
  if (counts.in_review) return 0;
  if (counts.in_progress || (counts.done && counts.todo)) return 1;
  return counts.todo || !counts.done ? 2 : 3;
}

const unknownPlanData: PlanIndexData = { counts: undefined, details: null };

type RowObservation = {
  answered: boolean;
  review: boolean;
  group: number;
  updated: number;
  failure: FailureDescription | null;
  retry: () => Promise<void>;
};

function PlanIndexRows({
  plans,
  archived,
  onOpen,
  pending,
  reactivate,
}: {
  plans: Plan[];
  archived: boolean;
  onOpen: (id: string) => void;
  pending: string;
  reactivate: (plan: Plan) => Promise<void>;
}) {
  const agents = usePlanAgents();
  const [observations, setObservations] = useState(
    () => new Map<string, RowObservation>(),
  );
  const observe = useCallback((id: string, row: RowObservation) => {
    setObservations((previous) => {
      const existing = previous.get(id);
      if (
        existing &&
        existing.answered === row.answered &&
        existing.review === row.review &&
        existing.group === row.group &&
        existing.updated === row.updated &&
        existing.failure === row.failure &&
        existing.retry === row.retry
      ) {
        return previous;
      }
      return new Map(previous).set(id, row);
    });
  }, []);
  const [pinnedOrder, setPinnedOrder] = useState<string[]>([]);
  const current = useMemo(
    () => new Map(plans.map((plan) => [plan.id, plan] as const)),
    [plans],
  );
  const pinned = useMemo(() => new Set(pinnedOrder), [pinnedOrder]);
  const arrived = plans.filter((plan) => !pinned.has(plan.id));
  const awaitingArrivals = arrived.some(
    (plan) => !observations.get(plan.id)?.answered,
  );
  if (!awaitingArrivals && arrived.length) {
    arrived.sort((a, b) => {
      const left = observations.get(a.id);
      const right = observations.get(b.id);
      return (
        Number(right?.review ?? false) - Number(left?.review ?? false) ||
        (right?.updated ?? 0) - (left?.updated ?? 0)
      );
    });
    setPinnedOrder([...pinnedOrder, ...arrived.map((plan) => plan.id)]);
  }
  const loading = pinnedOrder.length === 0 && awaitingArrivals;
  const order = [
    ...pinnedOrder.filter((id) => current.has(id)),
    ...arrived.map((plan) => plan.id),
  ];
  // Many Plans read in groups, in the order a person needs them. Each group
  // keeps the order above.
  const grouped = !archived && !loading && order.length > GROUP_ABOVE;
  const groups = (() => {
    if (!grouped) return [];
    const buckets: string[][] = GROUP_NAMES.map(() => []);
    for (const id of order) {
      const groupIndex = observations.get(id)?.group ?? 2;
      buckets[groupIndex]?.push(id);
    }
    const result: { name: string; ids: string[]; done: boolean }[] = [];
    for (let index = 0; index < GROUP_NAMES.length; index++) {
      const ids = buckets[index]!;
      if (ids.length) {
        result.push({ name: GROUP_NAMES[index]!, ids, done: index === 3 });
      }
    }
    return result;
  })();
  const shownOrder = grouped ? groups.flatMap((group) => group.ids) : order;
  const stepById = new Map(shownOrder.map((id, index) => [id, index + 1]));
  const list = useRef<HTMLUListElement>(null);
  const focus = useGroupedListFocus(list, shownOrder, "list-move");
  const failed = plans.flatMap((plan) => {
    const row = observations.get(plan.id);
    return row?.failure ? [{ failure: row.failure, retry: row.retry }] : [];
  });
  const retryable = failed.filter((row) => row.failure.action === "retry");
  const failure = (retryable[0] ?? failed[0])?.failure;

  function row(id: string, done: boolean) {
    const plan = current.get(id);
    if (!plan) return null;
    return (
      <ReadPlanIndexRow
        key={id}
        plan={plan}
        done={done}
        step={stepById.get(id) ?? 1}
        onOpen={onOpen}
        focus={focus.item(id)}
        observe={observe}
        agents={agents.get(id)}
      >
        {archived && (
          <span className="plan-index-action">
            <Tooltip
              content="Reactivate Plan"
              shortcut={shortcutLabel("list-open")}
            >
              <Button
                variant="outline"
                size="compact"
                disabled={pending === id}
                aria-label={`Reactivate ${plan.name}`}
                onClick={() => void reactivate(plan)}
              >
                <ArchiveRestore data-icon="inline-start" />{" "}
                <span className="plan-index-action-label">Reactivate</span>
              </Button>
            </Tooltip>
          </span>
        )}
      </ReadPlanIndexRow>
    );
  }

  return (
    <>
      {loading && <LoadingPlans count={Math.min(plans.length, 8)} />}
      {!loading && failure && (
        <FailureAlert
          size="compact"
          failure={failure}
          onRetry={() => void Promise.all(retryable.map((row) => row.retry()))}
        />
      )}
      <ul
        ref={list}
        className={loading ? undefined : "plan-index-list q-scroll"}
        hidden={loading}
        role="list"
        aria-label={archived ? "Archived Plans" : "Active Plans"}
      >
        {grouped
          ? groups.map((group) => (
              <Fragment key={group.name}>
                <li className="plan-index-group">
                  <h2>{group.name}</h2>
                  <Count>{group.ids.length}</Count>
                </li>
                {group.ids.map((id) => row(id, group.done))}
              </Fragment>
            ))
          : order.map((id) => row(id, false))}
      </ul>
    </>
  );
}

const ReadPlanIndexRow = memo(function ReadPlanIndexRow({
  plan,
  done,
  step,
  onOpen,
  focus,
  observe,
  agents,
  children,
}: {
  plan: Plan;
  done: boolean;
  step: number;
  onOpen: (id: string) => void;
  focus: GroupedListItemProps;
  observe: (id: string, row: RowObservation) => void;
  agents: ComponentProps<typeof PlanIndexRow>["agents"];
  children: ReactNode;
}) {
  const { value, failure, retry, current } = usePlanIndexData(plan.id);
  const waiting = useWaitingDelay(!value && !failure, plan.id);
  const open = useCallback(() => onOpen(plan.id), [onOpen, plan.id]);
  // The page needs enough information to sort a new row and show its Retry.
  // The row itself reads the data from the shared cache.
  useLayoutEffect(() => {
    observe(plan.id, {
      answered: current || failure !== null,
      review: (value?.counts?.in_review ?? 0) > 0,
      group: planGroup(value?.counts),
      updated: Date.parse(value?.details?.updated_at ?? "") || 0,
      failure,
      retry,
    });
  }, [current, failure, observe, plan.id, retry, value]);

  return (
    <PlanRowMenu plan={plan} ring="card" onOpen={open}>
      <li {...enter(step)} data-done={done || undefined}>
        {value || failure ? (
          <PlanIndexRow
            plan={plan}
            data={value ?? unknownPlanData}
            onOpen={open}
            focus={focus}
            agents={agents}
          >
            {children}
          </PlanIndexRow>
        ) : (
          <WaitingGate when={waiting}>
            <PlanIndexRowSkeleton />
          </WaitingGate>
        )}
      </li>
    </PlanRowMenu>
  );
});
