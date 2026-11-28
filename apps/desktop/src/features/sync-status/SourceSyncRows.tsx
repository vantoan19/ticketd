import { CircleDot } from "lucide-react";
import { useSyncExternalStore } from "react";
import { SourceIcon } from "@/features/settings/sources/SourceIcon";
import { SIGNED_OUT } from "@/features/settings/sources/source-rows";
import { useSourceActivity } from "@/features/tickets/source-activity";
import { ago } from "@/features/tickets/ticket-source";
import { workspaceClient } from "@/lib/api/workspace";
import type { SourceEntry } from "@/lib/api/sources";
import { formatTime } from "@/lib/format";
import { useNow } from "@/lib/use-now";
import { SyncStatusIndicator } from "./SyncStatusParts";
import type { SyncStatusLink, SyncStatusRow } from "./sync-status-model";

function targetFact(entry: SourceEntry) {
  const target = entry.connector.presentation?.target;
  if (!target || !entry.saved) return null;
  const value = entry.saved.config[target.field];
  const selected = (Array.isArray(value) ? value : [value]).filter(
    (item): item is string => typeof item === "string" && item.trim() !== "",
  );
  if (!selected.length) return null;
  if (entry.saved.provider === "github") {
    const names = selected.map((name) => name.split("/").at(-1) ?? name);
    return {
      label: selected.length === 1 ? "Repository" : "Repositories",
      value: (new Set(names).size === names.length ? names : selected).join(
        ", ",
      ),
    };
  }
  const label = selected.length === 1 ? target.label : `${target.label}s`;
  const labels = selected.map(
    (key) => entry.connection_presentation?.target_labels[key],
  );
  return {
    label,
    value: labels.every(Boolean) ? labels.join(", ") : String(selected.length),
  };
}

function externalLink(entry: SourceEntry): SyncStatusLink[] {
  const url = entry.connection_presentation?.open_url;
  if (!url) return [];
  return [
    {
      label:
        entry.connector.provider === "github"
          ? "Open on GitHub"
          : "Open in Linear",
      external: true,
      closeOnSelect: false,
      onClick: () => void workspaceClient.openLink(url).catch(() => {}),
    },
  ];
}

function subscribeToConnectivity(update: () => void) {
  window.addEventListener("online", update);
  window.addEventListener("offline", update);
  return () => {
    window.removeEventListener("online", update);
    window.removeEventListener("offline", update);
  };
}

export function useSourceSyncRows(): SyncStatusRow[] {
  const activity = useSourceActivity();
  const now = useNow();
  const online = useSyncExternalStore(
    subscribeToConnectivity,
    () => navigator.onLine,
  );
  const rows = (activity.entries ?? []).flatMap((entry): SyncStatusRow[] => {
    const { saved, connector } = entry;
    const id = saved?.id;
    if (!saved || !id) return [];
    const name = saved.name ?? connector.name;
    const health = activity.sources.find(
      (status) => status.connection_id === id,
    );
    const refreshing = activity.connectionRefreshes?.active.get(id);
    const running = activity.connectionRefreshes?.running[id];
    const result = activity.connectionRefreshes?.outcomes.get(id);
    const busy = !!refreshing || running !== undefined;
    const progress = running === undefined ? refreshing?.progress : running;
    const last = health?.last_refreshed_at;
    const relative = last ? ago(last, now) : null;
    const verified = activity.verifiedCredentials?.get(id);
    const lastError = result?.error ?? health?.error;
    const authFailure = SIGNED_OUT.includes(lastError?.code ?? "");
    const verifiedSinceFailure = !!verified && authFailure;
    const error = verifiedSinceFailure ? null : lastError;
    const signedOut = authFailure && !verifiedSinceFailure;
    const offline =
      !online || error?.code === "network" || error?.code === "offline";
    const openSettings = () => activity.openSettings(id);
    const canRefresh =
      !signedOut && !entry.unavailable && !!activity.connectionRefreshes;
    const refresh = () =>
      void activity.connectionRefreshes?.start(
        id,
        error?.code === "extension_crash_limit",
      );
    const state = entry.unavailable
      ? "Unavailable"
      : signedOut
        ? "Signed out"
        : offline
          ? "Offline"
          : health?.health === "delayed"
            ? "Delayed"
            : health?.health === "partial"
              ? "Partly refreshed"
              : !verifiedSinceFailure &&
                  (result?.error || health?.health === "unavailable")
                ? "Unavailable"
                : null;
    const issueCount = health?.unavailable_tickets ?? 0;
    const refreshingLabel = refreshing?.stopping
      ? "Canceling…"
      : running === undefined && refreshing?.ready && !progress
        ? "Waiting to refresh"
        : progress
          ? `Refreshing ${progress.total == null ? progress.completed : `${progress.completed} of ${progress.total}`}`
          : "Refreshing";
    const copyAt =
      last && Number.isFinite(Date.parse(last))
        ? formatTime(new Date(last))
        : null;
    const stateDetail =
      state && copyAt ? ` · showing the copy from ${copyAt}` : "";
    const status = busy
      ? refreshingLabel
      : state
        ? state + stateDetail
        : result?.canceled
          ? "Refresh canceled"
          : relative
            ? `Synced · ${relative}`
            : "Not refreshed yet";
    const interval = activity.intervalSecs;
    const target = targetFact(entry);
    const facts = [
      ...(target ? [target] : []),
      ...(health?.tracked_tickets != null
        ? [{ label: "Tickets", value: String(health.tracked_tickets) }]
        : []),
      ...(saved.account ? [{ label: "Account", value: saved.account }] : []),
      ...(signedOut
        ? [{ label: "Checks", value: "Paused until you sign in" }]
        : interval
          ? [
              {
                label: "Checks",
                value: `Every ${interval % 60 === 0 ? `${interval / 60} min` : `${interval} s`}`,
              },
            ]
          : []),
      ...(issueCount && state && !signedOut
        ? [{ label: "Issues", value: String(issueCount) }]
        : []),
    ];
    const tone = state
      ? offline
        ? "neutral"
        : "attention"
      : relative
        ? "positive"
        : undefined;
    const description =
      result?.cancelError ??
      (state && !signedOut
        ? (error?.message ?? health?.partial_message)
        : null);
    const primary = refreshing
      ? {
          label: "Cancel refresh",
          disabled: !refreshing.ready || refreshing.stopping,
          onClick: () => void activity.connectionRefreshes?.cancel(id),
        }
      : entry.unavailable || signedOut
        ? {
            label: entry.unavailable ? "Open Settings" : "Sign in",
            onClick: openSettings,
            closeOnSelect: true,
          }
        : state && canRefresh && !busy
          ? { label: "Retry", onClick: refresh }
          : undefined;
    return [
      {
        id: `source-${id}`,
        name,
        icon: <SourceIcon size={16} svg={connector.presentation?.icon_svg} />,
        detail: busy
          ? refreshingLabel
          : (state ??
            (result?.canceled
              ? "Canceled"
              : (relative ?? "Not refreshed yet"))),
        ...(state && !busy && { tone: offline ? "neutral" : "attention" }),
        ...(state && { urgency: offline ? "offline" : "attention" }),
        busy,
        action: {
          label: `Refresh ${name}`,
          onClick: refresh,
          disabled: !canRefresh,
        },
        card: {
          status: (
            <SyncStatusIndicator busy={busy} tone={busy ? undefined : tone}>
              {status}
            </SyncStatusIndicator>
          ),
          facts,
          ...(description && { description }),
          ...(primary && { primary }),
          links: [
            ...(!signedOut && !entry.unavailable ? externalLink(entry) : []),
            { label: "Settings", onClick: openSettings },
          ],
        },
      },
    ];
  });
  if (
    rows.length ||
    activity.entries === null ||
    activity.catalogObservation === 0
  )
    return rows;
  return [
    {
      id: "source-add",
      name: "No ticket sources",
      icon: <CircleDot size={16} />,
      placeholder: true,
      action: {
        label: "Add",
        kind: "text",
        closeOnSelect: true,
        onClick: () => activity.openSettings(),
      },
    },
  ];
}
