import { useCallback, useMemo, useRef, useState } from "react";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { plansClient, type Plan } from "@/lib/api/plans";
import { skip, useRead } from "@/lib/workspace-reads";
import {
  useTicketChanged,
  type ReturnedTickets,
} from "@/features/tickets/open-ticket";
import {
  useStatusLine,
  type StatusLineMessage,
} from "@/components/ui/use-status-line";
import { useOwnerEndingGuard } from "@/features/tabs/owner-ending";
import { planViewRead } from "./plan-reads";

/**
 * Loads one Plan's counts and members through the shared workspace reads and
 * runs its actions. Changes made inside the app or from the CLI refresh the
 * view cleanly; each change reports a write (`useTicketChanged`) so the Plan
 * and open tickets reflect it before `apply` resolves.
 */
export function usePlanView(planId: string, onArchived?: () => void) {
  const changed = useTicketChanged();
  const read = useRead(planViewRead, planId ? planId : skip);
  const [pending, setPending] = useState(false);
  const [actionError, setActionError] = useState<FailureDescription | null>(
    null,
  );
  // The change that failed, so Retry repeats exactly it.
  const lastChange = useRef<{
    change: () => Promise<ReturnedTickets | void>;
    action: string;
  } | null>(null);
  const [adding, setAdding] = useState(false);
  const [previousId, setPreviousId] = useState(planId);
  if (previousId !== planId) {
    setPreviousId(planId);
    setActionError(null);
    setAdding(false);
  }
  const readRetry = read.retry;
  /**
   * Runs a change, reports the write, and waits for shared reads to settle, so
   * the view shows the change when this resolves. A failure rejects, so the
   * caller reports it where it belongs (`usePlanAction`).
   */
  const apply = useCallback(
    async (change: () => Promise<ReturnedTickets | void>) => {
      setPending(true);
      try {
        const returned = await change();
        await changed(returned ?? null);
      } finally {
        setPending(false);
      }
    },
    [changed],
  );
  /**
   * Runs a change and reports whether it worked, keeping a failure as
   * `actionError` for a dialog to show. `action` names the change for that
   * failure, such as "add tickets to Docs launch".
   */
  const run = useCallback(
    async (
      change: () => Promise<ReturnedTickets | void>,
      action = "change this Plan",
    ) => {
      lastChange.current = { change, action };
      setActionError(null);
      try {
        await apply(change);
        return true;
      } catch (reason) {
        setActionError(describeFailure(reason, action));
        return false;
      }
    },
    [apply],
  );
  /** Repeats the change that failed. */
  const retry = useCallback(() => {
    const last = lastChange.current;
    return last ? run(last.change, last.action) : Promise.resolve(false);
  }, [run]);
  const reload = useCallback(() => {
    void readRetry();
  }, [readRetry]);
  const view = planId ? (read.value ?? null) : null;
  const loadError = planId ? read.failure : null;
  return useMemo(
    () => ({
      view,
      loadError,
      reload,
      pending,
      actionError,
      retry,
      adding,
      setAdding,
      run,
      apply,
      ...(onArchived && { onArchived }),
    }),
    [
      view,
      loadError,
      reload,
      pending,
      actionError,
      retry,
      adding,
      run,
      apply,
      onArchived,
    ],
  );
}

export type PlanViewState = ReturnType<typeof usePlanView>;

/**
 * Runs a Plan change from outside a dialog and reports it on the status line
 * of the pane it is used in (P6): `outcome` when it worked ("Archived Docs
 * launch · Undo"), else the failure in plain words with Retry when retrying
 * can succeed. Resolves to whether the change was made.
 */
export function usePlanAction({ apply }: Pick<PlanViewState, "apply">) {
  const statusLine = useStatusLine();
  return useCallback(
    async function act(
      change: () => Promise<ReturnedTickets | void>,
      action: string,
      outcome?: StatusLineMessage,
    ): Promise<boolean> {
      try {
        await apply(change);
        if (outcome) statusLine.show(outcome);
        return true;
      } catch (reason) {
        const failure = describeFailure(reason, action);
        statusLine.show({
          tone: "error",
          message: `${failure.title}. ${failure.sentence}`,
          details: failure.details,
          ...(failure.action === "retry" && {
            action: {
              label: "Retry",
              run: () => act(change, action, outcome),
            },
          }),
        });
        return false;
      }
    },
    [apply, statusLine],
  );
}

/**
 * Archives a Plan after checking for running terminals via `useOwnerEndingGuard()`.
 * Returns `{ archive, pending, dialog }` so callers (such as `PlanHeader` and
 * `PlanOverviewWrapUp`) can trigger archiving and render the confirmation dialog.
 */
export function usePlanArchive(plan: Plan, state: PlanViewState) {
  const act = usePlanAction(state);
  const ownerEnding = useOwnerEndingGuard();
  const archive = useCallback(() => {
    void ownerEnding.guard(
      {
        owner: { kind: "plan", id: plan.id },
        name: plan.name,
        action: "archive",
      },
      async () => {
        await act(
          async () => {
            await plansClient.change(plan.id, null, true);
            state.onArchived?.();
          },
          `archive ${plan.name}`,
          {
            message: `Archived ${plan.name}`,
            undo: () =>
              state.apply(() => plansClient.change(plan.id, null, false)),
          },
        );
      },
    );
  }, [act, ownerEnding, plan.id, plan.name, state]);
  return {
    archive,
    pending: ownerEnding.pending,
    dialog: ownerEnding.dialog,
  };
}

/** Archive with the same guard, Undo and Retry wherever it is triggered. */
export function useArchivePlan(plan: Plan, state: PlanViewState) {
  return usePlanArchive(plan, state).archive;
}
