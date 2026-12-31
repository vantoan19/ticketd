/**
 * The versions of one Design, oldest first, as the time line and the
 * conversation beside it name them.
 */
import { useMemo } from "react";
import type { ArtifactVersionSummary } from "@/lib/api/artifacts";
import { skip, useRead } from "@/lib/workspace-reads";
import { artifactVersionsRead } from "../../artifact-reads";
import { authorName, tellApart } from "../../history/history-words";

export type DesignVersion = {
  id: string;
  number: number;
  /** "v3", or "v3 · Codex" where offline saves share a number. */
  label: string;
  /** What changed, as far as anybody said. */
  note: string | null;
  /** The Agent that made it; null is the person. */
  by: string | null;
  maker: string;
  savedAt: string;
  current: boolean;
  approved: boolean;
  /** Cleanup took its Files. */
  released: boolean;
  /** Waits to be chosen over another from the same start. */
  contender: boolean;
  /** Lost such a choice; it cannot be restored. */
  passedOver: boolean;
  summary: ArtifactVersionSummary;
};

/** A draft that a newer version overtook is no version: it is not on the line. */
export function designVersions(
  all: ArtifactVersionSummary[],
): DesignVersion[] {
  const passed = new Set(all.find((each) => each.current)?.passed_over);
  return all
    .filter((each) => each.draft_base === null)
    .sort(
      (a, b) => a.number - b.number || a.saved_at.localeCompare(b.saved_at),
    )
    .map((each) => {
      const apart = tellApart(each, all);
      return {
        id: each.id,
        number: each.number,
        label: `v${each.number}${apart ? ` · ${apart}` : ""}`,
        note:
          each.note ??
          (each.restored_from === null
            ? null
            : `Restored from v${each.restored_from}`),
        by: each.saved_by,
        maker: authorName(each.saved_by),
        savedAt: each.saved_at,
        current: each.current,
        approved: each.approvals.length > 0,
        released: each.removed,
        contender: each.contender,
        passedOver: passed.has(each.id),
        summary: each,
      };
    });
}

export function useDesignVersions(artifactId: string | null) {
  const read = useRead(artifactVersionsRead, artifactId ?? skip);
  const versions = useMemo(() => designVersions(read.value ?? []), [read.value]);
  return {
    versions,
    all: read.value,
    failure: read.value ? null : read.failure,
    retry: read.retry,
  };
}
