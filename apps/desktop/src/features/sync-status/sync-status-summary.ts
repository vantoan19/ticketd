import { useEffect, useState, useSyncExternalStore } from "react";
import { useRestorePoints } from "@/features/backups/restore-points";
import {
  useChatClient,
  type HarnessStatus,
} from "@/features/chats/client";
import {
  USAGE_EXPIRY_MS,
  USAGE_FRESH_MS,
  harnessStore,
  harnessTargetKey,
  useAgentChecks,
  type UsageReading,
} from "@/features/chats/harness-store";
import { githubRepositoryHost } from "@/features/settings/sources/github-repositories";
import { SIGNED_OUT } from "@/features/settings/sources/source-rows";
import { useSettingsState } from "@/features/settings/use-settings-state";
import { useSyncStatus } from "@/features/sync/sync-status";
import {
  useSourceActivity,
  type SourceActivity,
} from "@/features/tickets/source-activity";
import type { AgentSkill } from "@/lib/api/agent-skills";
import type { SyncStatus } from "@/lib/sync-api";
import type { SyncStatusRow, SyncStatusTone } from "./sync-status-model";

export type SyncStatusSummary = {
  label: string;
  tone: SyncStatusTone;
  busy: boolean;
};

export type SyncRowSummary = Pick<SyncStatusRow, "urgency" | "busy">;

export function describeStatus(
  rows: readonly SyncRowSummary[],
): SyncStatusSummary {
  const busy = rows.some((row) => row.busy);
  const attention = rows.filter((row) => row.urgency === "attention").length;
  if (attention > 0)
    return {
      label:
        attention === 1 ? "1 thing needs you" : `${attention} things need you`,
      tone: "attention",
      busy,
    };
  if (rows.some((row) => row.urgency === "offline"))
    return { label: "Offline", tone: "neutral", busy };
  if (busy) return { label: "Syncing…", tone: "positive", busy };
  if (rows.some((row) => row.urgency === "pending"))
    return { label: "Changes waiting", tone: "neutral", busy };
  if (rows.some((row) => row.urgency === "slowed"))
    return { label: "Slowed down", tone: "neutral", busy };
  if (rows.length === 0 || rows.some((row) => row.urgency === "setup"))
    return { label: "Not syncing yet", tone: "neutral", busy };
  return { label: "Everything is synced", tone: "positive", busy };
}

function subscribeOnline(listener: () => void) {
  window.addEventListener("online", listener);
  window.addEventListener("offline", listener);
  return () => {
    window.removeEventListener("online", listener);
    window.removeEventListener("offline", listener);
  };
}

const AGENT_ATTENTION_STATUSES = new Set([
  "not_signed_in",
  "incompatible",
  "unavailable",
  "not_subscription",
]);

const SKILL_OK_STATES = new Set(["installed", "newer"]);

function workspaceRowSummary(status: SyncStatus | null): SyncRowSummary {
  if (
    !status ||
    status.connection === "not_connected" ||
    status.connection === "choosing"
  ) {
    return { urgency: "setup", busy: false };
  }
  const waiting = Math.max(
    status.pending_total ?? 0,
    status.pending_uploads.length,
  );
  const first = !status.recovery ? status.first_sync : null;
  const uploadProgress =
    !first && !status.recovery && status.syncing
      ? status.upload_progress
      : null;
  const uploading =
    !status.recovery && (!!uploadProgress || status.state === "upload_pending");
  const downloading =
    status.state === "attachment_download_pending" && !status.recovery;
  const working = !!first || (status.syncing ?? (uploading || downloading));
  const offline = status.recovery === "offline";
  const reviewing =
    status.state === "needs_attention" &&
    (!status.recovery ||
      ((status.recovery === "offline" || status.recovery === "rate_limited") &&
        status.needs_review.length > 0));
  const needsAttention =
    reviewing ||
    (status.recovery !== null
      ? status.recovery !== "offline" && status.recovery !== "rate_limited"
      : status.state === "needs_attention");
  const urgency: SyncRowSummary["urgency"] = needsAttention
    ? "attention"
    : offline
      ? "offline"
      : waiting > 0 || downloading
        ? "pending"
        : status.recovery === "rate_limited"
          ? "slowed"
          : !status.last_synced_at && !status.recovery
            ? "setup"
            : undefined;
  return { busy: working, ...(urgency && { urgency }) };
}

function backupsRowSummary(
  backups: ReturnType<typeof useRestorePoints>,
): SyncRowSummary {
  const points = backups.listing.list?.points ?? [];
  const newestBackup = points.find(({ problem }) => problem === null);
  const readFailure =
    backups.listing.status === "failed" ? backups.listing.failure : null;
  const backupFailure =
    backups.saveFailure ?? readFailure ?? backups.dailyFailure;
  const backupsAttention =
    !!backupFailure || (points.length > 0 && !newestBackup);
  return {
    busy: backups.busy,
    ...(backupsAttention && !backups.busy && { urgency: "attention" }),
  };
}

function sourceRowSummaries(
  activity: SourceActivity,
  online: boolean,
): SyncRowSummary[] {
  const github = activity.github;
  let githubStatus: "Needs sign-in" | "Unavailable" | null = null;
  if (github) {
    const repoHosts = new Set(
      github.repositories.map((row) => githubRepositoryHost(row.repository)),
    );
    const relevant = github.hosts.filter(({ host }) =>
      repoHosts.has(host.toLowerCase()),
    );
    if (relevant.some(({ state }) => state === "not_signed_in"))
      githubStatus = "Needs sign-in";
    else if (
      relevant.some(
        ({ state }) => state === "unavailable" || state === "not_installed",
      )
    )
      githubStatus = "Unavailable";
  }
  const rows: SyncRowSummary[] = [];
  for (const entry of activity.entries ?? []) {
    const { saved, connector } = entry;
    const builtInGithub =
      connector.provider === "github" && !saved ? github : null;
    const id = builtInGithub?.id ?? saved?.id;
    if (!id) continue;
    const health = activity.sources.find((item) =>
      builtInGithub
        ? item.provider === "github" && !item.connection_id
        : item.connection_id === id,
    );
    if (
      builtInGithub &&
      !builtInGithub.repositories.length &&
      !builtInGithub.has_tracked_tickets &&
      !(health?.tracked_tickets || health?.last_attempt_at)
    )
      continue;
    const refreshing = activity.connectionRefreshes?.active.get(id);
    const running = activity.connectionRefreshes?.running[id];
    const result = activity.connectionRefreshes?.outcomes.get(id);
    const busy = !!refreshing || running !== undefined;
    const verified = activity.verifiedCredentials?.get(id);
    const lastError = result?.error ?? health?.error;
    const authFailure =
      SIGNED_OUT.includes(lastError?.code ?? "") ||
      (builtInGithub !== null && githubStatus === "Needs sign-in");
    const unavailable =
      entry.unavailable ||
      (builtInGithub !== null && githubStatus === "Unavailable");
    const verifiedSinceFailure = !!verified && authFailure;
    const error = verifiedSinceFailure ? null : lastError;
    const signedOut = authFailure && !verifiedSinceFailure;
    const offline =
      !online || error?.code === "network" || error?.code === "offline";
    const hasProblem =
      unavailable ||
      signedOut ||
      offline ||
      health?.health === "delayed" ||
      health?.health === "partial" ||
      (!verifiedSinceFailure &&
        Boolean(result?.error || health?.health === "unavailable"));
    rows.push({
      busy,
      ...(hasProblem && { urgency: offline ? "offline" : "attention" }),
    });
  }
  return rows;
}

function agentRowSummaries(
  harnesses: readonly HarnessStatus[],
  targets: ReadonlyMap<string, { usage?: UsageReading | null | undefined }>,
  agentSkills: readonly AgentSkill[] | null | undefined,
  usageClock: number,
): { rows: SyncRowSummary[]; nextUsageDeadline: number } {
  let now = usageClock;
  for (const agent of harnesses) {
    const readAt = targets.get(harnessTargetKey(agent.id, agent.account_id))
      ?.usage?.observation?.read_at;
    if (readAt != null) now = Math.max(now, readAt * 1000);
  }
  let nextUsageDeadline = Infinity;
  const rows: SyncRowSummary[] = [];
  for (const agent of harnesses) {
    const reading = targets.get(
      harnessTargetKey(agent.id, agent.account_id),
    )?.usage;
    const signedOut =
      agent.status === "not_signed_in" ||
      reading?.answer?.state === "signed_out";
    const ready = agent.usable && !signedOut;
    const skill = agentSkills?.find((entry) => entry.id === agent.id);
    const needsSkill =
      ready &&
      skill !== undefined &&
      (!skill.state || !SKILL_OK_STATES.has(skill.state));
    let highUsage = false;
    const observation = reading?.observation;
    if (ready && observation?.read_at != null) {
      const readMs = observation.read_at * 1000;
      const expiryAt = readMs + USAGE_EXPIRY_MS;
      const freshAt = readMs + USAGE_FRESH_MS;
      const stale = now >= freshAt;
      if (now < expiryAt && (!stale || Boolean(observation.identity))) {
        for (const w of observation.windows) {
          const resetAt = w.resets_at !== null ? w.resets_at * 1000 : Infinity;
          if (resetAt > now && w.used_percent >= 80) {
            highUsage = true;
            const deadline = Math.min(
              expiryAt,
              !observation.identity ? freshAt : Infinity,
              resetAt,
            );
            if (deadline > now)
              nextUsageDeadline = Math.min(nextUsageDeadline, deadline);
          }
        }
      }
    }
    const rowNeedsAttention =
      signedOut ||
      needsSkill ||
      (!ready && AGENT_ATTENTION_STATUSES.has(agent.status)) ||
      highUsage;
    rows.push(rowNeedsAttention ? { urgency: "attention" } : {});
  }
  return { rows, nextUsageDeadline };
}

/**
 * Lightweight trigger summary for the closed sidebar footer button.
 * Computes the exact same `{ label, tone, busy }` as the full popover without
 * subscribing to minute-tick `useNow()` timers or building detail card JSX.
 */
export function useSyncStatusSummary(): SyncStatusSummary {
  const { status } = useSyncStatus();
  const backups = useRestorePoints(false);
  const activity = useSourceActivity();
  const { checks } = useAgentChecks({ readOnShow: false });
  const { agentSkills } = useSettingsState();
  const client = useChatClient();
  const store = harnessStore(client);
  const targets = useSyncExternalStore(store.subscribe, store.getTargets);
  const online = useSyncExternalStore(subscribeOnline, () => navigator.onLine);
  const [usageClock, setUsageClock] = useState(Date.now);

  const agentResult = agentRowSummaries(
    checks.harnesses,
    targets,
    agentSkills,
    usageClock,
  );
  const { nextUsageDeadline } = agentResult;

  // Schedule a one-shot wakeup ONLY when an active >=80% usage window has a
  // future expiry or reset deadline (never a periodic minute-tick interval).
  useEffect(() => {
    if (!Number.isFinite(nextUsageDeadline)) return;
    const delay = Math.max(0, nextUsageDeadline - Date.now());
    const timeout = window.setTimeout(() => setUsageClock(Date.now()), delay);
    return () => window.clearTimeout(timeout);
  }, [nextUsageDeadline]);

  return describeStatus([
    workspaceRowSummary(status),
    backupsRowSummary(backups),
    ...sourceRowSummaries(activity, online),
    ...agentResult.rows,
  ]);
}
