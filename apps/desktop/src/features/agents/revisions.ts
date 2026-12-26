import { useCallback, useEffect, useState } from "react";
import {
  proposalsClient,
  type Revision,
} from "@/features/agents/proposals-client";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useOnWorkspaceChange } from "@/lib/workspace-change";

/** The earlier settings of one Agent or Automation on this computer. */
export function useRevisions(targetId: string) {
  const [revisions, setRevisions] = useState<Revision[]>([]);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const load = useCallback(() => {
    proposalsClient.revisions(targetId).then(
      (found) => {
        setFailure(null);
        setRevisions(found);
      },
      (error: unknown) =>
        setFailure(describeFailure(error, "read the history")),
    );
  }, [targetId]);
  useEffect(load, [load]);
  useOnWorkspaceChange(load);
  return { revisions, failure, load };
}
