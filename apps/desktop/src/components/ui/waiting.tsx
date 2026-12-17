import type { ReactNode } from "react";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import type { FailureDescription } from "@/lib/api/describe-failure";
import type { WaitingState } from "@/lib/waiting";
import { WaitingImmediateContext } from "@/lib/waiting-context";

/**
 * Renders placeholders only once `when` is true (after the shared 300 ms clock),
 * marks nested `<Skeleton />` elements immediate so they never double-delay, and
 * emits a single `role="status"` announcement when `label` is provided.
 */
export function WaitingGate({
  when,
  label,
  children,
}: {
  when: boolean;
  label?: string | undefined;
  children: ReactNode;
}) {
  if (!when) return null;
  return (
    <WaitingImmediateContext value={true}>
      {label ? (
        <div role="status" aria-label={label}>
          {children}
        </div>
      ) : (
        children
      )}
    </WaitingImmediateContext>
  );
}

/**
 * Renders one read-backed region honestly from `WaitingState`:
 * - Failure with no kept value: block `FailureState` with Retry.
 * - Waiting >= 300 ms (`placeholder`): `loading` inside one `role="status"` region.
 * - Waiting < 300 ms with no value: nothing.
 * - Confirmed empty (`empty`): `empty` state.
 * - Kept/ready value: optional compact `FailureAlert` on failed refresh + `children(value)`.
 */
export function WaitingRegion<V>({
  state,
  loadingLabel,
  loading,
  empty,
  failed,
  children,
}: {
  state: WaitingState<V>;
  loadingLabel: string;
  loading: ReactNode;
  empty?: ReactNode;
  failed?: (
    failure: FailureDescription,
    retry: () => Promise<void>,
  ) => ReactNode;
  children: (value: V, state: WaitingState<V>) => ReactNode;
}) {
  if (!state.ready && state.failure) {
    return (
      <>
        {failed ? (
          failed(state.failure, state.retry)
        ) : (
          <FailureState
            failure={state.failure}
            onRetry={() => void state.retry()}
          />
        )}
      </>
    );
  }
  if (state.placeholder) {
    return (
      <WaitingGate when label={loadingLabel}>
        {loading}
      </WaitingGate>
    );
  }
  if (state.empty && empty !== undefined) {
    return <>{empty}</>;
  }
  if (state.value !== undefined) {
    return (
      <>
        {state.failure && (
          <FailureAlert
            size="compact"
            failure={state.failure}
            onRetry={() => void state.retry()}
          />
        )}
        {children(state.value, state)}
      </>
    );
  }
  return null;
}
