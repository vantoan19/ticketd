import type { SyncStatus } from "@/lib/sync-api";

/** The state of a connected Workspace in a word, with the tone of its dot. */
export function connectionState(status: SyncStatus): {
  tone: "positive" | "neutral" | "attention";
  label: string;
} {
  switch (status.recovery) {
    case null:
      return { tone: "positive", label: "Connected" };
    case "offline":
      return { tone: "neutral", label: "Offline" };
    case "rate_limited":
      return { tone: "neutral", label: "Slowed down" };
    case "authorization_expired":
      return { tone: "attention", label: "Signed out" };
    case "folder_missing":
      return { tone: "attention", label: "Folder missing" };
    case "storage_full":
      return { tone: "attention", label: "Storage full" };
    case "service_changed":
    case "cli_unavailable":
    case "error":
      return { tone: "attention", label: "Not syncing" };
  }
}

/** A recovery that needs the person takes precedence over the Inbox review. */
export function workspaceSyncNeedsReview(status: SyncStatus) {
  return (
    status.state === "needs_attention" &&
    (!status.recovery ||
      ((status.recovery === "offline" || status.recovery === "rate_limited") &&
        status.needs_review.length > 0))
  );
}

/** Compact Settings nav mark for a sync status that needs the person (matches `statusRow(status, 0).label`). */
export function syncNeedLabel(status: SyncStatus): string {
  if (workspaceSyncNeedsReview(status)) {
    return status.needs_review.length ? "Needs review" : "Needs attention";
  }
  return connectionState(status).label;
}
