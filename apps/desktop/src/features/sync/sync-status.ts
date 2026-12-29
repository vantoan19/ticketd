import { createContext, useContext, useEffect } from "react";
import type { SyncProvider, SyncStatus } from "@/lib/sync-api";

export type SyncStatusValue = {
  /** The latest sync status; `null` until the first read, or when it cannot be read. */
  status: SyncStatus | null;
  /** Shows the status a sync command just answered with, ahead of the next poll. */
  apply: (status: SyncStatus) => void;
  /** Reads the status now. Rejects when it cannot be read. */
  refresh: () => Promise<SyncStatus>;
  /** Opens Settings › Sync. */
  openSettings: (provider?: SyncProvider) => void;
  /** Opens the records that need review. */
  openReview: () => void;
};

export type SyncNavigation = {
  openSettings: (provider?: SyncProvider) => void;
  openReview: () => void;
};

/** Without a provider (a view rendered alone) nothing syncs and nothing is shown. */
const defaultSyncStatus: SyncStatusValue = {
  status: null,
  apply: () => {},
  refresh: () => Promise.reject(new Error("sync status is not available")),
  openSettings: () => {},
  openReview: () => {},
};

export const SyncStatusContext =
  createContext<SyncStatusValue>(defaultSyncStatus);

/** True when mounted inside `SyncStatusProvider` (so `status.needs_review` is live). */
export function useHasSyncStatusProvider(): boolean {
  return useContext(SyncStatusContext) !== defaultSyncStatus;
}

/** How the app shell opens Settings › Sync and the records to review; see `useSyncNavigation`. */
export const SyncNavigationContext = createContext<
  (navigation: SyncNavigation) => void
>(() => {});

/** Sync status for every place that shows it; `SyncStatusProvider` owns the one poll. */
export function useSyncStatus(): SyncStatusValue {
  return useContext(SyncStatusContext);
}

/** The app shell says where Settings › Sync and the records to review open. */
export function useSyncNavigation(navigation: SyncNavigation) {
  const setNavigation = useContext(SyncNavigationContext);
  useEffect(() => setNavigation(navigation));
}

/** More than this many records to review make their own group in the Inbox,
 * which the sidebar counts as one. */
export const GROUPED_CONFLICTS = 3;

/** How many changes wait to upload; the list may hold only the first of them. */
export function pendingCount(
  status: Pick<SyncStatus, "pending_uploads" | "pending_total">,
): number {
  return status.pending_total ?? status.pending_uploads.length;
}

/** Whether Settings › Workspace sync shows the connected settings view (not setup or first sync). */
export function isSyncConnectedView(status: SyncStatus | null): boolean {
  return (
    status?.connection === "connected" &&
    (!status.first_sync || status.recovery !== null)
  );
}

/** "3 changes", "1 change". */
export function changes(count: number): string {
  return `${count.toLocaleString("en-US")} ${count === 1 ? "change" : "changes"}`;
}
