import { useState, useSyncExternalStore } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureAlert } from "@/components/ui/failure-alert";
import { SourceIcon } from "@/features/settings/sources/SourceIcon";
import { repositoryName } from "@/features/settings/sources/github-repositories";
import {
  isExtensionLatched,
  SIGNED_OUT,
  githubSourceRow,
} from "@/features/settings/sources/source-rows";
import { useSourceActivity } from "@/features/tickets/source-activity";
import { ago } from "@/features/tickets/ticket-source";
import {
  describeFailure,
  describeSourceRefreshFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { workspaceClient } from "@/lib/api/workspace";
import type { SourceEntry } from "@/lib/api/sources";
import { formatTime, pauseDeadline } from "@/lib/format";
import { useNow } from "@/lib/use-now";
import { SyncStatusIndicator } from "./SyncStatusParts";
import type { SyncStatusLink, SyncStatusRow } from "./sync-status-model";

function targetFact(entry: SourceEntry) {
  const target = entry.source.presentation?.target;
  if (!target || !entry.saved) return null;
  const value = entry.saved.config[target.field];
  const selected = (Array.isArray(value) ? value : [value]).filter(
    (item): item is string => typeof item === "string" && item.trim() !== "",
  );
  if (!selected.length) return null;
  const presentation = entry.connection_presentation;
  const label =
    selected.length === 1
      ? target.label
      : (presentation?.target_plural ?? `${target.label}s`);
  const labels = selected.map((key) => presentation?.target_labels[key]);
  return {
    label,
    value: labels.every(Boolean) ? labels.join(", ") : String(selected.length),
  };
}

type LinkAttempt = { url: string; failure: FailureDescription | null };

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
  const [launches, setLaunches] = useState<ReadonlyMap<string, LinkAttempt>>(
    () => new Map(),
  );
  const now = useNow();
  const online = useSyncExternalStore(
    subscribeToConnectivity,
    () => navigator.onLine,
  );
  const github = activity.github;
  const githubRow = github ? githubSourceRow(github, now) : undefined;
  const rows = (activity.entries ?? []).flatMap((entry): SyncStatusRow[] => {
    const { saved, source } = entry;
    const builtInGithub =
      source.provider === "github" && !saved ? github : null;
    const id = builtInGithub?.id ?? saved?.id;
    if (!id) return [];
    const health = activity.sources.find((status) =>
      builtInGithub
        ? status.provider === "github" && !status.connection_id
        : status.connection_id === id,
    );
    if (
      builtInGithub &&
      !builtInGithub.repositories.length &&
      !builtInGithub.has_tracked_tickets &&
      !(health?.tracked_tickets || health?.last_attempt_at)
    )
      return [];
    const name = saved?.name ?? source.name;
    const refreshing = activity.connectionRefreshes?.active.get(id);
    const running = activity.connectionRefreshes?.running[id];
    const result = activity.connectionRefreshes?.outcomes.get(id);
    const busy = !!refreshing || running !== undefined;
    const progress = running ?? refreshing?.progress;
    const last = health?.last_refreshed_at;
    const relative = last ? ago(last, now) : null;
    const verified = activity.verifiedCredentials?.get(id);
    const lastError = result?.error ?? health?.error;
    const authFailure =
      SIGNED_OUT.includes(lastError?.code ?? "") ||
      (builtInGithub && githubRow?.status === "Needs sign-in");
    const unavailable =
      entry.unavailable ||
      (builtInGithub && githubRow?.status === "Unavailable");
    const verifiedSinceFailure = !!verified && authFailure;
    const error = verifiedSinceFailure ? null : lastError;
    const signedOut = authFailure && !verifiedSinceFailure;
    const lifecycleFailure =
      error?.code === "extension_approval_retired" ||
      error?.code === "extension_shutdown_unconfirmed";
    const offline =
      !lifecycleFailure &&
      (!online || error?.code === "network" || error?.code === "offline");
    const openSettings = () => activity.openSettings(id);
    const canRefresh =
      !signedOut && !unavailable && !!activity.connectionRefreshes;
    const programPaused =
      activity.pausedProgramConnections?.includes(id) ||
      (!!entry.plugin_name && result?.error?.code === "extension_crash_limit");
    const refresh = () =>
      void activity.connectionRefreshes?.start(
        id,
        programPaused ||
          (!entry.plugin_name && isExtensionLatched(error?.code)),
      );
    const state = unavailable
      ? "Unavailable"
      : programPaused
        ? "Stopped"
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
    const repositories = builtInGithub?.repositories ?? [];
    const target = repositories.length
      ? {
          label: repositories.length === 1 ? "Repository" : "Repositories",
          value: repositories
            .map(({ repository }) => repositoryName(repository))
            .join(", "),
        }
      : targetFact(entry);
    const account = builtInGithub
      ? [
          ...new Set(
            builtInGithub.hosts.flatMap(({ login }) => (login ? [login] : [])),
          ),
        ].join(", ")
      : saved?.account;
    const pauseTime =
      health?.health === "delayed" && !signedOut && !unavailable
        ? pauseDeadline(health?.retry_after, now)
        : null;
    const facts = [
      ...(target ? [target] : []),
      ...(health?.tracked_tickets != null
        ? [{ label: "Tickets", value: String(health.tracked_tickets) }]
        : []),
      ...(account ? [{ label: "Account", value: account }] : []),
      ...(signedOut
        ? [{ label: "Checks", value: "Paused until you sign in" }]
        : pauseTime
          ? [{ label: "Checks", value: `Paused until ${pauseTime}` }]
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
    const refreshFailure =
      state && !signedOut
        ? error
          ? describeSourceRefreshFailure(
              { ...error, ...(offline && { code: "offline" }) },
              `refresh ${name}`,
            )
          : health?.partial_message
            ? describeFailure(
                new Error(health.partial_message),
                `refresh all of ${name}`,
              )
            : null
        : null;
    const cancelFailure = result?.cancelError
      ? describeFailure(
          new Error(result.cancelError),
          `cancel the ${name} refresh`,
        )
      : null;
    const url = entry.connection_presentation?.open_url;
    const link = launches.get(id);
    const currentLaunch = link?.url === url ? link : undefined;
    const external: SyncStatusLink | null =
      url && !signedOut && !unavailable
        ? {
            label: entry.connection_presentation?.open_label ?? "Open source",
            external: true,
            closeOnSelect: false,
            disabled: currentLaunch?.failure === null,
            onClick: () => {
              const attempt = { url, failure: null };
              setLaunches((previous) => new Map(previous).set(id, attempt));
              const finish = (failure: FailureDescription | null) => {
                setLaunches((previous) => {
                  if (previous.get(id) !== attempt) return previous;
                  const next = new Map(previous);
                  if (failure) next.set(id, { url: attempt.url, failure });
                  else next.delete(id);
                  return next;
                });
              };
              void workspaceClient.openLink(url).then(
                () => finish(null),
                (reason: unknown) =>
                  finish(describeFailure(reason, `open ${name}`)),
              );
            },
          }
        : null;
    const failure = currentLaunch?.failure ?? cancelFailure ?? refreshFailure;
    const primary = refreshing
      ? {
          label: "Cancel refresh",
          disabled: !refreshing.ready || refreshing.stopping,
          onClick: () => void activity.connectionRefreshes?.cancel(id),
        }
      : unavailable || signedOut
        ? {
            label: unavailable ? "Open Settings" : "Sign in",
            onClick: openSettings,
            closeOnSelect: true,
          }
        : state &&
            canRefresh &&
            !busy &&
            (!refreshFailure || refreshFailure.action === "retry")
          ? { label: programPaused ? "Try again" : "Retry", onClick: refresh }
          : undefined;
    return [
      {
        id: `source-${id}`,
        name,
        icon: <SourceIcon size={16} svg={source.presentation?.icon_svg} />,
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
          ...(failure && {
            children: <FailureAlert size="compact" failure={failure} />,
          }),
          ...(primary && { primary }),
          links: [
            ...(external ? [external] : []),
            { label: "Settings", onClick: openSettings },
          ],
        },
      },
    ];
  });
  if (rows.length || activity.entries === null || activity.catalogLoading)
    return rows;
  return [
    {
      id: "source-add",
      name: "No ticket sources",
      icon: <DesktopIcon name="CircleDot" />,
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
