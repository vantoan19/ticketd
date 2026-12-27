import { useCallback } from "react";
import { syncReview, type ConflictSummary } from "@/lib/sync-review-api";
import { read, useRead } from "@/lib/workspace-reads";

const conflictsRead = read<null, ConflictSummary[]>({
  key: "sync-conflicts",
  call: () => syncReview.conflicts(),
  failure: "load the records that need review",
});
const NONE: ConflictSummary[] = [];

/**
 * The records that Need review, read again whenever the Workspace changes. A
 * Workspace without sync answers with none. A read that fails says nothing
 * about the records, so the last answer stays until the next read.
 */
export function useConflicts(): {
  conflicts: ConflictSummary[];
  reload: () => void;
} {
  const { value = NONE, retry } = useRead(conflictsRead, null);
  const reload = useCallback(() => {
    void retry();
  }, [retry]);
  return { conflicts: value, reload };
}
