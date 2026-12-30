import { registerReplaceReset } from "@/lib/workspace-reads/replace-hooks";

let trashedCacheRevision: number | undefined;
const trashedCache = new Map<string, Promise<boolean>>();
const trashedInFlight = new Map<string, Promise<boolean>>();

/** Resets cached document-trash lookups on Workspace replacement and between tests. */
export function clearTrashedDocumentCache() {
  trashedCacheRevision = undefined;
  trashedCache.clear();
  trashedInFlight.clear();
}

registerReplaceReset(clearTrashedDocumentCache);

/** Deduplicates and caches per-revision document-trash checks for Markdown chips. */
export function lookupDocumentTrashed(
  id: string,
  revision: number | undefined,
  read: (id: string) => Promise<{ trashed?: boolean } | null | undefined>,
): Promise<boolean> {
  if (revision !== undefined) {
    if (trashedCacheRevision !== revision) {
      trashedCacheRevision = revision;
      trashedCache.clear();
    }
    const cached = trashedCache.get(id);
    if (cached) return cached;
    if (trashedCache.size >= 256) trashedCache.clear();
    const request = Promise.resolve(read(id))
      .then((document) => document?.trashed === true)
      .catch(() => {
        if (trashedCache.get(id) === request) trashedCache.delete(id);
        return false;
      });
    trashedCache.set(id, request);
    return request;
  }
  const pending = trashedInFlight.get(id);
  if (pending) return pending;
  const request = Promise.resolve(read(id))
    .then((document) => document?.trashed === true)
    .catch(() => false)
    .finally(() => {
      if (trashedInFlight.get(id) === request) trashedInFlight.delete(id);
    });
  trashedInFlight.set(id, request);
  return request;
}
