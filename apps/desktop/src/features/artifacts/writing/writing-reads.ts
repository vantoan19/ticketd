import { useEffect, useEffectEvent } from "react";
import { artifactAttempts } from "@/lib/api/artifact-attempts";
import { read } from "@/lib/workspace-reads";
import type { ArtifactFilters } from "../artifact-reads";

export const artifactAttemptsRead = read({
  key: "artifact-attempts",
  call: (artifactId: string) => artifactAttempts.list(artifactId),
  failure: "check what is being written",
});

export const artifactLibraryAttemptsRead = read({
  key: "artifact-library-attempts",
  call: (filters: ArtifactFilters) =>
    artifactAttempts.library({ ...filters, limit: 0, offset: 0 }),
  failure: "check what is being written",
});

export const artifactAttemptRead = read({
  key: "artifact-attempt",
  call: (id: string) => artifactAttempts.open(id),
  failure: "open what is being written",
});

/** How often a list that shows something being written is read again. */
export const QUIET_CHECK_MS = 15_000;

/**
 * Quiet is worked out when an attempt is read and moves no change token, so what
 * shows one being written is read again on a timer, and only then.
 */
export function useReadWhileWriting(
  writing: boolean,
  reread: () => Promise<void>,
) {
  const again = useEffectEvent(() => void reread());
  useEffect(() => {
    if (!writing) return;
    const timer = setInterval(again, QUIET_CHECK_MS);
    return () => clearInterval(timer);
  }, [writing]);
}
