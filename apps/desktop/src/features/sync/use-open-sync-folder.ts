import { useState } from "react";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { syncApi, type SyncStatus } from "@/lib/sync-api";

export function workspaceSyncBinding(status: SyncStatus | null): string | null {
  if (status?.connection !== "connected") return null;
  return JSON.stringify([
    status.provider,
    status.account,
    status.connection_id,
    status.folder,
    status.s3,
  ]);
}

type FolderAttempt = {
  binding: string | null;
  id: symbol | null;
  failure: FailureDescription | null;
};

/** Shows the newest open failure for the current Workspace connection. */
export function useOpenSyncFolder(status: SyncStatus | null) {
  const binding = workspaceSyncBinding(status);
  const [attempt, setAttempt] = useState<FolderAttempt>({
    binding,
    id: null,
    failure: null,
  });
  // Disconnecting retires the attempt even if the same folder is reconnected later.
  if (attempt.binding !== binding) {
    setAttempt({ binding, id: null, failure: null });
  }

  function open(action: string) {
    const id = Symbol();
    setAttempt({ binding, id, failure: null });
    void syncApi.openFolder().catch((reason: unknown) => {
      setAttempt((current) =>
        current.id === id
          ? { ...current, failure: describeFailure(reason, action) }
          : current,
      );
    });
  }

  return {
    open,
    failure: attempt.binding === binding ? attempt.failure : null,
  };
}
