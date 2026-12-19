import {
  useCallback,
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useVisible } from "@/lib/workspace-reads/visibility-context";
import { syncReview, type Availability } from "@/lib/sync-review-api";
import { useWorkspaceChange, useWorkspaceScope } from "@/lib/workspace-change";

const POLL_MS = 2000;
const MAX_AVAILABILITY_IDS = 1000; // The native attachment_availability limit.

type ReadAnswer =
  | { state: "answered"; item: Availability | undefined }
  | { state: "failed"; failure: FailureDescription };
type Answers = Map<string, ReadAnswer>;
type Waiting = {
  ids: string[];
  resolve: (items: Answers) => void;
};
const pendingReads = new Map<symbol, Waiting[]>();

/**
 * Share native reads among callers in the same turn. A fulfilled batch marks
 * every requested ID as answered, including successful omissions.
 */
function readAvailability(scope: symbol, ids: string[]): Promise<Answers> {
  return new Promise((resolve) => {
    const pending = pendingReads.get(scope);
    if (pending) {
      pending.push({ ids, resolve });
      return;
    }
    const waiting: Waiting[] = [{ ids, resolve }];
    pendingReads.set(scope, waiting);
    void Promise.resolve().then(async () => {
      pendingReads.delete(scope);
      const all = [...new Set(waiting.flatMap((item) => item.ids))];
      const requests: Promise<void>[] = [];
      const answers: Answers = new Map();
      for (let start = 0; start < all.length; start += MAX_AVAILABILITY_IDS) {
        const ids = all.slice(start, start + MAX_AVAILABILITY_IDS);
        requests.push(
          syncReview.availability(ids).then(
            (items) => {
              const indexed = new Map<string, Availability>();
              for (const item of items) indexed.set(item.id, item);
              for (const id of ids)
                answers.set(id, { state: "answered", item: indexed.get(id) });
            },
            (reason: unknown) => {
              const failure = describeFailure(
                reason,
                "check where the file is stored",
              );
              for (const id of ids)
                answers.set(id, { state: "failed", failure });
            },
          ),
        );
      }
      await Promise.all(requests);
      for (const item of waiting) {
        const found: Answers = new Map();
        for (const id of item.ids) {
          const answer = answers.get(id);
          if (answer) found.set(id, answer);
        }
        item.resolve(found);
      }
    });
  });
}

/**
 * Where a managed Attachment's file is, in the app's storage words (set
 * CO-16): "On this computer", or "Not downloaded" while its bytes are only in
 * Google Drive, so it never reads like a Drive reference ("Google Drive").
 * Without sync every file is local.
 */
export function storageWord(availability: Availability | undefined): string {
  if (availability?.state === "downloading") return "Downloading…";
  if (availability?.state === "not_downloaded") return "Not downloaded";
  return "On this computer";
}

/**
 * Whether the bytes of the named managed Attachments are on this desktop,
 * keyed by id, and the action that fetches one. It follows Workspace changes
 * and, while a file is downloading, asks again every two seconds.
 */
export function useAvailability(
  ids: string[],
  enabled = true,
): {
  of: (id: string) => Availability | undefined;
  download: (id: string) => Promise<void>;
  /** True if this ID was answered successfully or does not need a storage read. */
  knownFor: (id: string) => boolean;
  failureFor: (id: string) => FailureDescription | undefined;
  retry: () => void;
} {
  const key = ids.join("\n");
  const idsToRead = useMemo(() => new Set(key ? key.split("\n") : []), [key]);
  const change = useWorkspaceChange();
  const scope = useWorkspaceScope();
  const visible = useVisible() && enabled;
  const [result, setResult] = useState<{
    scope: symbol;
    found: Map<string, Availability | undefined>;
    failures: Map<string, FailureDescription>;
  }>();
  const current = result?.scope === scope ? result : undefined;
  // Downloads this view asked for that have not answered yet.
  const [pending, setPending] = useState<{ scope: symbol; ids: string[] }>();
  const requested = pending?.scope === scope ? pending.ids : [];
  const [tick, setTick] = useState(0);
  const retry = useCallback(() => setTick((value) => value + 1), []);
  const answered = useRef<{
    key: string;
    scope: symbol;
    change: number;
    tick: number;
    waiting: boolean;
  }>(undefined);
  const waiting = requested.length > 0;
  const currentScope = useRef<symbol | undefined>(scope);
  useLayoutEffect(() => {
    currentScope.current = scope;
    return () => {
      currentScope.current = undefined;
    };
  }, [scope]);
  const applyAnswers = useEffectEvent((origin: symbol, next: Answers) => {
    if (scope !== origin) return false;
    // Keep answers for folded members so a failed refresh after unfolding can
    // still show their last confirmed state. Only the requested IDs are read.
    const found = new Map(current?.found);
    const failures = new Map(current?.failures);
    for (const [id, answer] of next) {
      if (answer.state === "answered") {
        found.set(id, answer.item);
        failures.delete(id);
      } else failures.set(id, answer.failure);
    }
    setResult({ scope, found, failures });
    return (
      waiting ||
      [...idsToRead].some((id) => found.get(id)?.state === "downloading")
    );
  });
  const polling =
    waiting ||
    [...idsToRead].some(
      (id) => current?.found.get(id)?.state === "downloading",
    );
  const needsPoll = useEffectEvent(() => polling);
  useEffect(() => {
    if (!visible || !idsToRead.size) return;
    let active = true;
    let timer: number | undefined;
    const poll = () => {
      timer = window.setTimeout(retry, POLL_MS);
    };
    const last = answered.current;
    if (
      last?.scope === scope &&
      last.change === change &&
      last.key === key &&
      last.tick === tick &&
      last.waiting === waiting
    ) {
      if (needsPoll()) poll();
    } else {
      void readAvailability(scope, [...idsToRead]).then((next) => {
        if (!active) return;
        answered.current = { scope, change, key, tick, waiting };
        if (applyAnswers(scope, next)) poll();
      });
    }
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [idsToRead, key, change, scope, tick, waiting, visible, retry]);
  const download = useCallback(
    async (id: string) => {
      if (currentScope.current !== scope) return;
      setPending((previous) => ({
        scope,
        ids: [...(previous?.scope === scope ? previous.ids : []), id],
      }));
      try {
        // Answers when the file is here; progress is read meanwhile.
        await syncReview.download(id);
      } finally {
        if (currentScope.current === scope) {
          setPending((previous) => {
            if (previous?.scope !== scope) return previous;
            const ids = [...previous.ids];
            ids.splice(ids.indexOf(id), 1);
            return { scope, ids };
          });
          setTick((value) => value + 1);
        }
      }
    },
    [scope],
  );
  return {
    of: (id) => {
      const item = idsToRead.has(id) ? current?.found.get(id) : undefined;
      // The host marks the file as downloading a moment after it was asked to.
      return item?.state === "not_downloaded" && requested.includes(id)
        ? { ...item, state: "downloading" }
        : item;
    },
    download,
    knownFor: (id) => !idsToRead.has(id) || current?.found.has(id) === true,
    failureFor: (id) =>
      idsToRead.has(id) ? current?.failures.get(id) : undefined,
    retry,
  };
}
