import { useEffect, useMemo, useRef, useState } from "react";
import { useSteady } from "@/lib/steady";
import { keepUnchanged } from "@/lib/workspace-reads";
import {
  onSourceRefreshActivity,
  sourcesClient,
  toSourceFailure,
  type SourceRefreshActivity,
  type SourceRefreshProgress,
  type SourceStatus,
} from "@/lib/api/sources";

type Request = {
  id: string;
  ready: boolean;
  stopping: boolean;
  progress?: SourceRefreshProgress;
};

type Outcome = {
  attempt: string | null;
  error?: { code: string; message: string };
  cancelError?: string;
  canceled?: boolean;
};

const initial: SourceRefreshActivity = {
  generation: 0,
  finished: 0,
  connections: {},
};

const lastAttempt = (health: readonly SourceStatus[], id: string) =>
  health.find((row) => row.connection_id === id)?.last_attempt_at ?? null;

/** Shared between Settings and the popup, so navigating never loses Cancel. */
export function useSourceConnectionRefresh(
  health: readonly SourceStatus[],
  readHealth: () => void,
  observe = true,
) {
  const [activity, setActivity] = useState(initial);
  const requests = useRef(new Map<string, Request>());
  const [active, setActive] = useState<ReadonlyMap<string, Request>>(new Map());
  const [latest, setLatest] = useState(new Map<string, Outcome>());

  useEffect(() => {
    if (!observe) return;
    let current = true;
    let unlisten: (() => void) | undefined;
    let generation = -1;
    let finished = 0;
    const apply = (next: SourceRefreshActivity) => {
      if (!current || next.generation <= generation) return;
      generation = next.generation;
      setActivity((last) => keepUnchanged(last, next));
      if (next.finished > finished) {
        finished = next.finished;
        readHealth();
      }
    };
    void onSourceRefreshActivity(apply)
      .then(
        (dispose) => {
          if (current) unlisten = dispose;
          else dispose();
        },
        () => {},
      )
      .then(() => {
        if (current) void sourcesClient.refreshActivity().then(apply, () => {});
      });
    return () => {
      current = false;
      unlisten?.();
    };
  }, [observe, readHealth]);

  const attemptFor = (id: string) => lastAttempt(health, id);
  const outcomes = useMemo(
    () =>
      new Map(
        [...latest].filter(
          ([id, result]) => result.attempt === lastAttempt(health, id),
        ),
      ),
    [latest, health],
  );

  function update(id: string, request: Request | null) {
    if (request) requests.current.set(id, request);
    else requests.current.delete(id);
    setActive(new Map(requests.current));
  }

  const start = useSteady(async (id: string, retry: boolean) => {
    if (requests.current.has(id) || Object.hasOwn(activity.connections, id))
      return;
    const refreshId = crypto.randomUUID();
    const attempt = attemptFor(id);
    setLatest((current) => {
      const next = new Map(current);
      next.delete(id);
      return next;
    });
    update(id, { id: refreshId, ready: false, stopping: false });
    try {
      const report = await sourcesClient.refresh(undefined, id, retry, {
        id: refreshId,
        update(event) {
          const request = requests.current.get(id);
          if (request?.id !== refreshId) return;
          update(
            id,
            event.kind === "started"
              ? { ...request, ready: true }
              : { ...request, progress: event },
          );
        },
      });
      if (report.failures.length) throw report.failures[0];
    } catch (reason) {
      const failure = toSourceFailure(reason);
      const outcome =
        failure.code === "refresh_canceled"
          ? { attempt, canceled: true }
          : {
              attempt,
              error: { code: failure.code, message: failure.message },
            };
      setLatest((current) => new Map(current).set(id, outcome));
    } finally {
      update(id, null);
      readHealth();
    }
  });

  const cancel = useSteady(async (id: string) => {
    const request = requests.current.get(id);
    if (!request?.ready || request.stopping) return;
    update(id, { ...request, stopping: true });
    try {
      if (await sourcesClient.cancelRefresh(request.id)) return;
    } catch (reason) {
      const cancelError = toSourceFailure(reason).message;
      setLatest((current) =>
        new Map(current).set(id, { attempt: attemptFor(id), cancelError }),
      );
    }
    const latest = requests.current.get(id);
    if (latest?.id === request.id) update(id, { ...latest, stopping: false });
  });

  const running = activity.connections;
  return useMemo(
    () => ({ active, running, outcomes, start, cancel }),
    [active, running, outcomes, start, cancel],
  );
}
