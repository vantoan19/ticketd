import {
  createContext,
  useCallback,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { type BatchedRead, useReadMany } from "@/lib/workspace-reads";
import { syncReview, type Availability } from "@/lib/sync-review-api";
import { useWorkspaceScope } from "@/lib/workspace-change";

const availabilityRead: BatchedRead<Availability> = {
  kind: "read",
  key: "file-availability",
  limit: 1000, // The native attachment_availability limit.
  call: async (ids) =>
    new Map(
      (await syncReview.availability(ids)).map((item) => [item.id, item]),
    ),
  failure: "check where the file is stored",
  pollWhile: (value) =>
    typeof value === "object" &&
    value !== null &&
    "state" in value &&
    value.state === "downloading",
};

/** Whether to keep a preview and whether a new read of its bytes may start. */
export type ThumbnailAvailability = {
  available: boolean;
  current: boolean;
};

/**
 * The Files whose storage a list is checking again. Every change starts a check of all
 * of them, so a list says it here, to the thumbnails that still wait for their picture,
 * and gives its rows `THUMBNAIL_HERE` or `THUMBNAIL_AWAY`, which a check does not move.
 */
export const StorageChecks = createContext<ReadonlySet<string>>(new Set());
export const THUMBNAIL_HERE: ThumbnailAvailability = {
  available: true,
  current: true,
};
export const THUMBNAIL_AWAY: ThumbnailAvailability = {
  available: false,
  current: true,
};

export function storageWord(availability: Availability | undefined): string {
  if (availability?.state === "downloading") return "Downloading…";
  if (availability?.state === "not_downloaded") return "Not downloaded";
  return "On this computer";
}

/** The shared storage answer for each current File. Null means the Workspace
 * no longer lists that ID. Kept revisions have their own preview and download. */
export function useAvailability(ids: string[], enabled = true) {
  const requested = new Set(ids);
  const result = useReadMany(availabilityRead, ids, enabled);
  const scope = useWorkspaceScope();
  const [pending, setPending] = useState<{ scope: symbol; ids: string[] }>();
  const currentScope = useRef<symbol | undefined>(scope);
  useLayoutEffect(() => {
    currentScope.current = scope;
    return () => {
      currentScope.current = undefined;
    };
  }, [scope]);
  const { retry } = result;
  const download = useCallback(
    async (id: string) => {
      if (currentScope.current !== scope) return;
      setPending((previous) => ({
        scope,
        ids: [...(previous?.scope === scope ? previous.ids : []), id],
      }));
      try {
        await syncReview.download(id);
      } finally {
        if (currentScope.current === scope) {
          setPending((previous) => {
            if (previous?.scope !== scope) return previous;
            const ids = [...previous.ids];
            ids.splice(ids.indexOf(id), 1);
            return { scope, ids };
          });
          void retry(id);
        }
      }
    },
    [retry, scope],
  );
  const hereFor = (id: string) =>
    !requested.has(id) || result.value(id)?.state === "downloaded";
  const currentFor = (id: string) => !requested.has(id) || result.current(id);
  function failedRead(ids: Iterable<string> = requested) {
    if (!result.shown) return;
    const failures = [...new Set(ids)].flatMap((id) => {
      const failure = result.failure(id);
      return failure ? [{ id, failure }] : [];
    });
    const retryable = failures.filter(
      ({ failure }) => failure.action === "retry",
    );
    const first = retryable[0] ?? failures[0];
    return (
      first && {
        failure: first.failure,
        onRetry: () => void Promise.all(retryable.map(({ id }) => retry(id))),
      }
    );
  }
  return {
    of: (id: string) => {
      const item = result.value(id);
      return item?.state === "not_downloaded" &&
        pending?.scope === scope &&
        pending.ids.includes(id)
        ? { ...item, state: "downloading" as const }
        : (item ?? undefined);
    },
    // Callers that did not ask about this ID have their own route to its bytes.
    knownFor: (id: string) =>
      !requested.has(id) || result.value(id) !== undefined,
    hereFor,
    currentFor,
    thumbnailFor: (id: string): ThumbnailAvailability => ({
      available: hereFor(id),
      current: currentFor(id),
    }),
    failedRead,
    omittedFor: (id: string) => result.value(id) === null,
    failureFor: result.failure,
    download,
    retry: () => retry(),
    retryFor: retry,
  };
}
