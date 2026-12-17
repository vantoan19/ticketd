import { useEffect, useSyncExternalStore } from "react";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  getGithubReadiness,
  type GithubHost,
  type GithubMigrationNotice,
  type GithubReadinessSnapshot,
} from "@/lib/api/github";

export type GithubChecks = {
  hosts: GithubHost[];
  migration_notices: GithubMigrationNotice[];
  checking: boolean;
} & (
  | { phase: "idle" | "loading" | "done" }
  | { phase: "failed"; failure: FailureDescription }
);

const IDLE: GithubChecks = {
  phase: "idle",
  hosts: [],
  migration_notices: [],
  checking: false,
};

export function createGithubChecksStore(
  read: (
    force: boolean,
  ) => Promise<GithubReadinessSnapshot> = getGithubReadiness,
  { resetOnLastUnsubscribe = false }: { resetOnLastUnsubscribe?: boolean } = {},
) {
  let snapshot: GithubChecks = IDLE;
  let reading: Promise<boolean> | undefined;
  let forcing: Promise<boolean> | undefined;
  let request = 0;
  const listeners = new Set<() => void>();

  const publish = (next: GithubChecks) => {
    snapshot = next;
    listeners.forEach((notify) => notify());
  };

  const reset = () => {
    request += 1;
    reading = undefined;
    forcing = undefined;
    snapshot = IDLE;
  };

  const refresh = (force = false): Promise<boolean> => {
    const pending = forcing ?? (force ? undefined : reading);
    if (pending) return pending;
    const started = ++request;
    const attempt = read(force)
      .then(
        (result) => {
          if (started !== request) return false;
          publish({
            phase: "done",
            hosts: result.hosts,
            migration_notices: result.migration_notices,
            checking: false,
          });
          return true;
        },
        (reason: unknown) => {
          if (started !== request) return false;
          publish({
            phase: "failed",
            failure: describeFailure(reason, "check GitHub sign-in"),
            hosts: snapshot.hosts,
            migration_notices: snapshot.migration_notices,
            checking: false,
          });
          return false;
        },
      )
      .finally(() => {
        if (reading === attempt) reading = undefined;
        if (forcing === attempt) forcing = undefined;
      });
    if (force) forcing = attempt;
    else reading = attempt;
    publish({
      phase: "loading",
      hosts: snapshot.hosts,
      migration_notices: snapshot.migration_notices,
      checking: true,
    });
    return attempt;
  };

  return {
    getSnapshot: () => snapshot,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
        if (resetOnLastUnsubscribe && listeners.size === 0) reset();
      };
    },
    refresh,
    reset,
  };
}

const defaultStore = createGithubChecksStore(
  (force) => getGithubReadiness(force),
  { resetOnLastUnsubscribe: true },
);

export function resetGithubChecks() {
  defaultStore.reset();
}

const checkGithubAgain = async () => {
  await defaultStore.refresh(true);
};

export function useGithubChecks({
  readOnShow = true,
}: { readOnShow?: boolean } = {}) {
  const checks = useSyncExternalStore(
    defaultStore.subscribe,
    defaultStore.getSnapshot,
  );
  useEffect(() => {
    if (readOnShow) void defaultStore.refresh(false);
  }, [readOnShow]);
  return {
    checks,
    refresh: defaultStore.refresh,
    checkAgain: checkGithubAgain,
  };
}
