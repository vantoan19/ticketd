import type { Returned } from "./catalog";
import { useReads } from "./reads-context";

/**
 * Updates cached declared reads in place via `fillRead` / `updateRead` /
 * `updatePagedRead` without starting a write invalidation wave (e.g. syncing an
 * already-read or confirmed record into list/board caches).
 */
export function usePrime(): (returned: Returned) => void {
  return useReads("usePrime").prime;
}
