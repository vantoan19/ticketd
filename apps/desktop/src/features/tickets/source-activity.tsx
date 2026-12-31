import { createContext, useContext } from "react";
import type { FailureDescription } from "@/lib/api/describe-failure";
import type { GithubIntegration } from "@/lib/api/github";
import type { useSourceConnectionRefresh } from "./useSourceConnectionRefresh";
import type { SourceEntry, SourceStatus } from "@/lib/api/sources";

/**
 * How the configured sources are doing right now, for every place that shows it:
 * the sync status popup, the list header and the detail rail. The workspace owns the
 * data; this only carries it down.
 */
export type SourceActivity = {
  /** A refresh is running (startup, periodic or explicit). */
  refreshing: boolean;
  /** Persisted status of each source with a saved configuration or a past run. */
  sources: SourceStatus[];
  pausedProgramConnections?: readonly string[] | undefined;
  connectionRefreshes?: ReturnType<typeof useSourceConnectionRefresh>;
  /**
   * The sources this build offers and what is saved for each, read once by the
   * workspace. `null` where no workspace provides it (a view rendered alone).
   */
  entries: SourceEntry[] | null;
  catalogLoading?: boolean;
  github?: GithubIntegration | null;
  catalogFailure?: FailureDescription | null;
  githubFailure?: FailureDescription | null;
  githubReadinessFailure?: FailureDescription | null;
  /** Requests a new read of the source catalog. */
  readCatalog?: () => void;
  /** Checks the device registry for the active list; the return value releases the request. */
  checkCatalogForPage?: (page: string) => () => void;
  checkedCatalogPage?: string | null;
  refreshGithubReadiness?: (force?: boolean) => Promise<boolean>;
  checkGithubReadiness?: () => void;
  /** How often sources refresh by themselves, in seconds; `null` when unknown. */
  intervalSecs: number | null;
  /** Opens the connection's settings, or the Sources overview. */
  openSettings: (connection?: string) => void;
  /** Refreshes every source now, as the Retry and Refresh actions do. */
  refreshAll: () => Promise<void>;
  verifiedCredentials?: ReadonlyMap<string, { account: string; read: number }>;
  healthReadFailure?: number;
  /** Reloads health, optionally acknowledging an accepted credential update. */
  readHealth?: (verified?: { connection: string; account: string }) => void;
};

export const SourceActivityContext = createContext<SourceActivity>({
  refreshing: false,
  sources: [],
  entries: null,
  intervalSecs: null,
  openSettings: () => {},
  refreshAll: async () => {},
});

export function useSourceActivity(): SourceActivity {
  return useContext(SourceActivityContext);
}
