import { useEffect, useState } from "react";
import type { FailureDescription } from "@/lib/api/describe-failure";
import { loadingDelayMs } from "@/lib/motion-tokens";
import {
  withCurrent,
  type PagedState,
  type ReadState,
  type ReadStatus,
} from "@/lib/workspace-reads";

/**
 * The single 300 ms waiting clock (`--dur-loading-delay`; reduced motion keeps
 * 300 ms), with no minimum display time: returns `true` only while `waiting`
 * has stayed true past the delay, and drops back to `false` immediately when
 * `waiting` becomes false or `resetKey` changes.
 */
export function useWaitingDelay(waiting: boolean, resetKey?: unknown): boolean {
  const [elapsed, setElapsed] = useState<{ active: boolean; key: unknown }>({
    active: false,
    key: resetKey,
  });
  if ((!waiting && elapsed.active) || !Object.is(elapsed.key, resetKey)) {
    setElapsed({ active: false, key: resetKey });
  }
  useEffect(() => {
    if (!waiting) return;
    const timer = window.setTimeout(() => {
      setElapsed({ active: true, key: resetKey });
    }, loadingDelayMs());
    return () => window.clearTimeout(timer);
  }, [waiting, resetKey]);
  return waiting && elapsed.active && Object.is(elapsed.key, resetKey);
}

export type WaitingOptions<V> = {
  /** Whether a settled value counts as empty (defaults to empty array, null, or undefined). */
  isEmpty?: (value: V) => boolean;
  /** Keep showing previous arguments' value past 300 ms when `keepPreviousData` is active. */
  keepPreviousPastDelay?: boolean;
  /** Resets the 300 ms delay clock when identity changes during an unbroken wait. */
  resetKey?: unknown;
};

export type WaitingState<V> = {
  value: V | undefined;
  /** True only after a settled read for these arguments (never for `keepPreviousData`). */
  ready: boolean;
  /** True while waiting on an unanswered read (first read, or new args with `keepPreviousData`). */
  waiting: boolean;
  /** True only after `--dur-loading-delay` (300 ms) has elapsed while waiting. */
  placeholder: boolean;
  /** True only after a settled non-failing answer that satisfies `isEmpty`. */
  empty: boolean;
  failure: FailureDescription | null;
  retry: () => Promise<void>;
  status: ReadStatus;
  readonly current: boolean;
};

function defaultIsEmpty(value: unknown): boolean {
  if (value === null || value === undefined) return true;
  if (Array.isArray(value)) return value.length === 0;
  return false;
}

/**
 * Single waiting interface over `useRead` and `usePagedRead` status:
 * - Waits 300 ms (`--dur-loading-delay`, kept under reduced motion) before showing placeholders.
 * - Clears placeholders immediately on answer (no minimum display time).
 * - Reports `empty` only after a successful non-failing answer.
 * - Keeps the last value and exposes `failure` + `retry` (`describeFailure`, ADR 0013) on failed refreshes.
 */
export function useWaiting<V>(
  read: ReadState<V> | PagedState<V>,
  {
    isEmpty = defaultIsEmpty,
    keepPreviousPastDelay = false,
    resetKey,
  }: WaitingOptions<V> = {},
): WaitingState<V> {
  const waiting = read.status === "loading";
  const delayed = useWaitingDelay(waiting, resetKey);
  const ready = read.status === "ready";
  const placeholder =
    keepPreviousPastDelay && read.value !== undefined ? false : delayed;
  const empty =
    ready &&
    read.failure === null &&
    read.value !== undefined &&
    isEmpty(read.value);

  return withCurrent(
    {
      value: read.value,
      ready,
      waiting,
      placeholder,
      empty,
      failure: read.failure,
      retry: read.retry,
      status: read.status,
    },
    () => read.current,
  );
}
